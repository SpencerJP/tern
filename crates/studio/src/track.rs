//! One track as the audio thread has it: an instrument, the notes it plays and how loud it is.
//!
//! A track works from its own copy of the playhead and shares nothing it can change, so tracks can
//! later be left out, frozen or spread over threads.

use tern_dsp::{LinearSmoother, db_to_gain};
use tern_engine::{Event, Position, Transport};
use tern_session::synth::Audio;
use tern_song::{File, Id, Pad, Played, TICKS, TempoMap};

use crate::lane::{Lane, Move, Now, STEP, Target, pan_at, real, volume_at};

/// The most samples rendered in one go.
pub const FRAMES: usize = 1024;
/// How long a change of volume takes, so that it does not click.
const FADE_MS: f32 = 10.0;

/// Something that turns notes into sound, as a track's instrument does. A block is `begin`, then any number of `play` and
/// `render`, then `end`. All of it runs on the audio thread, so it must not allocate or wait.
pub trait Source: Send {
    fn begin(&mut self) {}
    /// Acts at the point rendered up to. Also called between blocks.
    fn play(&mut self, event: Event);
    /// As a `NoteOn`, this many semitones from the sound's own pitch. An instrument that cannot
    /// bend one note alone plays it as it is.
    fn start(&mut self, note: u8, velocity: f32, _pitch: i32) {
        self.play(Event::NoteOn { note, velocity });
    }
    fn render(&mut self, out: [&mut [f32]; 2], transport: &Transport);
    fn end(&mut self) {}
    /// Moves a parameter, by its place in the synth's `layout`, to a value in exactly this many
    /// samples, or at once for 0. It is automation's from then on, until `release`.
    fn automate(&mut self, _param: usize, _value: f32, _samples: u32) {}
    /// Gives a parameter back to whoever sets it by hand.
    fn release(&mut self, _param: usize) {}
    /// Whether it is silent and will stay so until a note starts.
    fn asleep(&self) -> bool;
    /// Changes the pads of a drum kit under whatever is sounding, and says what will not sound as
    /// it should. `file` has their patches. This allocates, so not while rendering.
    fn set_pads(&mut self, _file: &File, _pads: &[Pad]) -> Vec<String> {
        Vec::new()
    }
    /// How many synths are still to be made.
    fn pending(&self) -> usize {
        0
    }
    /// Makes one of them, which takes a few milliseconds, and says what will not sound as it
    /// should. `None` when there are none left. This allocates, so not while rendering.
    fn build_next(&mut self) -> Option<Vec<String>> {
        None
    }
}

impl Source for Audio {
    fn begin(&mut self) {
        Audio::begin(self);
    }

    fn play(&mut self, event: Event) {
        Audio::play(self, event);
    }

    fn render(&mut self, out: [&mut [f32]; 2], transport: &Transport) {
        Audio::render(self, out, transport);
    }

    fn end(&mut self) {
        Audio::end(self);
    }

    fn automate(&mut self, param: usize, value: f32, samples: u32) {
        Audio::automate(self, param, value, samples);
    }

    fn release(&mut self, param: usize) {
        Audio::release(self, param);
    }

    fn asleep(&self) -> bool {
        Audio::asleep(self)
    }
}

/// Stands in for an instrument this version does not have.
pub struct Silence;

impl Source for Silence {
    fn play(&mut self, _: Event) {}

    fn render(&mut self, [left, right]: [&mut [f32]; 2], _: &Transport) {
        left.fill(0.0);
        right.fill(0.0);
    }

    fn asleep(&self) -> bool {
        true
    }
}

/// The playhead. Every note before `at` has been acted on, and none from `at` on.
#[derive(Clone, Copy)]
pub struct Clock<'a> {
    pub map: &'a TempoMap,
    pub rate: f64,
    pub playing: bool,
    /// Samples from the start of the song.
    pub at: u64,
    /// The first sample of the loop, and the first after it.
    pub cycle: Option<(u64, u64)>,
}

impl Clock<'_> {
    /// Moves on by at most `frames`, stopping where the loop ends. Returns how far, and whether
    /// it went back to the loop's start.
    pub fn advance(&mut self, frames: usize) -> (usize, bool) {
        if !self.playing {
            return (frames, false);
        }
        match self.cycle {
            // Started beyond the loop, it plays on to the end of the song.
            Some((start, end)) if start < end && self.at < end => {
                let left = usize::try_from(end - self.at).unwrap_or(usize::MAX);
                if left <= frames {
                    self.at = start;
                    return (left, true);
                }
            }
            _ => {}
        }
        self.at += frames as u64;
        (frames, false)
    }
}

/// How loud a track is, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

impl Strip {
    /// The gain on the left and on the right.
    pub(crate) fn levels(self) -> [f32; 2] {
        let gain = db_to_gain(self.gain_db);
        // Turning one side down and never the other up, so a centred track is as it was made.
        [(1.0 - self.pan).min(1.0), (1.0 + self.pan).min(1.0)].map(|side| gain * side)
    }
}

/// A note this track has started and not yet ended.
#[derive(Clone, Copy)]
struct Sounding {
    note: u32,
    /// Where it started and where it ends, in ticks. The start tells it from other notes.
    start: u32,
    end: u32,
}

pub struct Track {
    pub id: Id,
    pub strip: Strip,
    pub left: Box<[f32]>,
    pub right: Box<[f32]>,
    instrument: Box<dyn Source>,
    notes: Vec<Played>,
    /// The first note not yet started.
    next: usize,
    /// At most one for each pitch.
    sounding: [Sounding; 128],
    count: usize,
    /// The volume on each side, by the strip or by lanes.
    gains: [LinearSmoother; 2],
    /// 1, or 0 where a switch silences it.
    heard: LinearSmoother,
    lanes: Vec<Lane>,
    /// How far it is into a step of the lanes. The synth counts its own steps in the same way, so
    /// the two begin together and the lanes give it no more to do.
    since: u32,
    /// The lanes have to start afresh: the playhead or the lanes themselves are elsewhere now.
    jump: bool,
    /// The loudest it has been on each side since someone last asked.
    peaks: [f32; 2],
}

/// The largest of these samples and what came before.
pub fn loudest(before: f32, side: &[f32]) -> f32 {
    side.iter().fold(before, |most, s| most.max(s.abs()))
}

/// The first note on or after a sample. `notes` are by time.
fn first_from(notes: &[Played], clock: &Clock) -> usize {
    notes.partition_point(|n| clock.map.sample(n.at, clock.rate) < clock.at)
}

impl Track {
    pub fn new(id: Id, instrument: Box<dyn Source>, strip: Strip, rate: f32) -> Self {
        let mut gains = [LinearSmoother::new(0.0), LinearSmoother::new(0.0)];
        gains.iter_mut().for_each(|g| g.prepare(rate, FADE_MS));
        let mut heard = LinearSmoother::new(0.0);
        heard.prepare(rate, FADE_MS);
        Self {
            id,
            strip,
            left: vec![0.0; FRAMES].into(),
            right: vec![0.0; FRAMES].into(),
            instrument,
            notes: Vec::new(),
            next: 0,
            sounding: [Sounding {
                note: 0,
                start: 0,
                end: 0,
            }; 128],
            count: 0,
            gains,
            heard,
            lanes: Vec::new(),
            since: 0,
            jump: true,
            peaks: [0.0; 2],
        }
    }

    pub fn asleep(&self) -> bool {
        self.instrument.asleep()
    }

    /// The instrument itself, for what is not a part of playing the song.
    pub fn instrument(&mut self) -> &mut dyn Source {
        &mut *self.instrument
    }

    /// How many synths its instrument has still to make.
    pub fn pending(&self) -> usize {
        self.instrument.pending()
    }

    /// A key that someone strikes, or with no velocity lets go of. Not one of the song's notes.
    pub fn key(&mut self, note: u8, velocity: f32) {
        if velocity > 0.0 {
            self.instrument.start(note, velocity, 0);
        } else {
            self.instrument.play(Event::NoteOff { note });
        }
    }

    /// How loud it has been on each side since the last call.
    pub fn take_peaks(&mut self) -> [f32; 2] {
        std::mem::take(&mut self.peaks)
    }

    /// How many notes it has started and not ended.
    pub fn sounding(&self) -> usize {
        self.count
    }

    /// `heard` is false if this or another track's switches silence it. Its notes go on unheard,
    /// so that it is in the right place when it comes back.
    pub fn mix(&mut self, heard: bool) {
        self.heard.set_target(if heard { 1.0 } else { 0.0 });
        self.level();
    }

    /// Goes to the strip's volume and pan, but for what a lane has.
    fn level(&mut self) {
        let mut free = true;
        let mut strip = self.strip;
        for lane in self.lanes.iter().filter(|l| !l.taken) {
            // Not known until it has begun, and then it sets the gains itself.
            match lane.target {
                Target::Volume => strip.gain_db = volume_at(lane.sent.unwrap_or_default()),
                Target::Pan => strip.pan = pan_at(lane.sent.unwrap_or_default()),
                Target::Param(_) => continue,
            }
            free &= lane.sent.is_some();
        }
        if free {
            let levels = strip.levels();
            for (smoother, level) in self.gains.iter_mut().zip(levels) {
                smoother.set_target(level);
            }
        }
    }

    /// Skips the fade to a new volume, for a track that has not been heard yet.
    pub fn mix_at_once(&mut self) {
        let all = self.gains.iter_mut().chain([&mut self.heard]);
        all.for_each(|g| g.snap(g.target()));
    }

    /// Replaces the automation, and returns the old for freeing elsewhere. What someone has taken
    /// over stays with them.
    pub fn swap_lanes(&mut self, mut lanes: Vec<Lane>) -> Vec<Lane> {
        for lane in &mut lanes {
            let mut old = self.lanes.iter().filter(|l| l.target == lane.target);
            lane.taken = old.any(|l| l.taken);
        }
        let old = std::mem::replace(&mut self.lanes, lanes);
        for lane in &old {
            if let Target::Param(param) = lane.target
                && !self.lanes.iter().any(|l| l.target == lane.target)
            {
                self.instrument.release(param);
            }
        }
        self.jump = true;
        self.level();
        old
    }

    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    /// Lets someone move by hand what a lane has been moving. False if none has.
    pub fn take_over(&mut self, target: Target) -> bool {
        let mut lanes = self.lanes.iter_mut();
        let Some(lane) = lanes.find(|l| l.target == target && !l.taken) else {
            return false;
        };
        lane.taken = true;
        lane.sent = None;
        match target {
            Target::Param(param) => self.instrument.release(param),
            _ => self.level(),
        }
        true
    }

    /// Has the lanes move again what was taken over.
    pub fn give_back(&mut self) {
        for lane in &mut self.lanes {
            self.jump |= std::mem::take(&mut lane.taken);
        }
    }

    /// Sends everything that is automated to where it is to be at the end of this step.
    fn steer(&mut self, clock: &Clock) {
        let ticks = |samples: u32| {
            let on = if clock.playing { samples } else { 0 };
            let at = clock.at + u64::from(on);
            clock.map.moment(at, clock.rate).beats * f64::from(TICKS)
        };
        let now = Now {
            left: STEP - self.since,
            rate: clock.rate,
            ahead: &ticks,
            jump: std::mem::take(&mut self.jump),
            quiet: self.instrument.asleep(),
        };
        // The volume and the pan come to one thing, the gain on each side.
        let mut strip = self.strip;
        let mut both: [Option<(Strip, u32)>; 2] = [None, None];
        let mut rest = 0;
        for lane in &mut self.lanes {
            let moves = lane.step(&now);
            if let Target::Param(param) = lane.target {
                for Move { to, samples } in moves.into_iter().flatten() {
                    let value = real(lane.target, to);
                    self.instrument.automate(param, value, samples);
                }
                continue;
            }
            // One that moves must not hurry the other's jump.
            rest = rest.max(lane.rest(now.left));
            // Where the other has got to counts too, in whichever order they are.
            for (slot, step) in both.iter_mut().zip(moves) {
                let to = step.as_ref().map(|m| m.to).or(lane.sent);
                if let Some(to) = to.filter(|_| !lane.taken) {
                    match lane.target {
                        Target::Volume => strip.gain_db = volume_at(to),
                        _ => strip.pan = pan_at(to),
                    }
                }
                let longest = slot.map_or(0, |(_, samples)| samples);
                *slot = match step {
                    Some(step) => Some((strip, step.samples.max(longest))),
                    None => slot.map(|(_, samples)| (strip, samples)),
                };
            }
        }
        for (strip, samples) in both.into_iter().flatten() {
            let samples = if samples == 0 { 0 } else { samples.max(rest) };
            for (smoother, level) in self.gains.iter_mut().zip(strip.levels()) {
                smoother.glide(level, samples);
            }
        }
    }

    /// Replaces the notes, which must be by time, and returns the old ones for freeing elsewhere.
    /// Of the notes that are sounding, those still in the list go on, to their new ends.
    pub fn swap_notes(&mut self, notes: Vec<Played>, clock: &Clock) -> Vec<Played> {
        let old = std::mem::replace(&mut self.notes, notes);
        self.next = first_from(&self.notes, clock);
        let mut i = 0;
        while i < self.count {
            let Sounding { note, start, .. } = self.sounding[i];
            let from = self.notes.partition_point(|n| n.at < start);
            let same = self.notes[from..]
                .iter()
                .take_while(|n| n.at == start)
                .find(|n| n.note == note);
            match same {
                // If its new end has passed, the next block ends it.
                Some(same) => {
                    self.sounding[i].end = same.end;
                    i += 1;
                }
                None => self.stop(i),
            }
        }
        old
    }

    /// Ends what it started and makes ready to play from the playhead.
    pub fn seek(&mut self, clock: &Clock) {
        self.silence();
        self.next = first_from(&self.notes, clock);
        self.jump = true;
    }

    /// Ends every note it started. Keys that someone is holding are not among them.
    pub fn silence(&mut self) {
        while self.count > 0 {
            self.stop(self.count - 1);
        }
    }

    fn stop(&mut self, index: usize) {
        let note = self.sounding[index].note as u8;
        self.instrument.play(Event::NoteOff { note });
        self.count -= 1;
        self.sounding[index] = self.sounding[self.count];
    }

    /// Acts on everything due by the playhead: ends first, so a note can follow another of its
    /// pitch.
    fn act(&mut self, clock: &Clock) {
        let due = |tick| clock.map.sample(tick, clock.rate) <= clock.at;
        let mut i = 0;
        while i < self.count {
            if due(self.sounding[i].end) {
                self.stop(i);
            } else {
                i += 1;
            }
        }
        while let Some(&Played {
            at,
            end,
            velocity,
            note,
            pitch,
        }) = self.notes.get(self.next)
            && due(at)
        {
            self.next += 1;
            let ringing = &self.sounding[..self.count];
            if let Some(same) = ringing.iter().position(|s| s.note == note) {
                self.stop(same);
            }
            // Always so for a compiled list; checked because the list may come from outside.
            if note > 127 || self.count == self.sounding.len() {
                continue;
            }
            self.sounding[self.count] = Sounding {
                note,
                start: at,
                end,
            };
            self.count += 1;
            let note = note as u8;
            self.instrument.start(note, velocity, pitch);
        }
    }

    /// The sample of the next thing to act on.
    fn next_event(&self, clock: &Clock) -> Option<u64> {
        let ends = self.sounding[..self.count].iter().map(|s| s.end);
        let tick = ends.chain(self.notes.get(self.next).map(|n| n.at)).min()?;
        Some(clock.map.sample(tick, clock.rate))
    }

    /// Fills the start of `left` and `right`, `frames` samples of them, at most `FRAMES`.
    pub fn render(&mut self, mut clock: Clock, frames: usize) {
        let frames = frames.min(FRAMES);
        self.instrument.begin();
        let mut done = 0;
        while done < frames {
            let mut most = frames - done;
            let moment = clock.map.moment(clock.at, clock.rate);
            let mut transport = Transport {
                tempo: moment.bpm as f32,
                playing: clock.playing,
                position: None,
            };
            if !self.lanes.is_empty() {
                // First, so that a note that starts here starts with the right sound.
                if self.since == 0 || self.jump {
                    self.steer(&clock);
                }
                most = most.min((STEP - self.since) as usize);
            }
            if clock.playing {
                if let Some(change) = clock.map.next_change(clock.at, clock.rate) {
                    let until = change.saturating_sub(clock.at).max(1);
                    most = most.min(usize::try_from(until).unwrap_or(usize::MAX));
                }
                self.act(&clock);
                transport.position = Some(Position {
                    beats: moment.beats,
                    seconds: moment.seconds,
                });
                if let Some(event) = self.next_event(&clock) {
                    let until = event.saturating_sub(clock.at).max(1);
                    most = most.min(usize::try_from(until).unwrap_or(usize::MAX));
                }
            }
            let (moved, back) = clock.advance(most);
            let part = done..done + moved;
            let out = [&mut self.left[part.clone()], &mut self.right[part.clone()]];
            self.instrument.render(out, &transport);
            self.fade(part);
            self.since = (self.since + moved as u32) % STEP;
            done += moved;
            if back {
                self.seek(&clock);
            }
        }
        self.instrument.end();

        let sides = [&self.left[..frames], &self.right[..frames]];
        for (side, peak) in sides.into_iter().zip(&mut self.peaks) {
            *peak = loudest(*peak, side);
        }
    }

    /// Turns part of what was just made up or down.
    fn fade(&mut self, part: std::ops::Range<usize>) {
        let mut after = self.heard;
        let sides = [&mut self.left[part.clone()], &mut self.right[part]];
        for (side, gain) in sides.into_iter().zip(&mut self.gains) {
            let mut heard = self.heard;
            let still = |s: &LinearSmoother| s.current() == s.target();
            if still(gain) && still(&heard) {
                let gain = gain.target() * heard.target();
                side.iter_mut().for_each(|s| *s *= gain);
            } else {
                let both = |s: &mut f32| *s *= gain.advance(1) * heard.advance(1);
                side.iter_mut().for_each(both);
            }
            after = heard;
        }
        self.heard = after;
    }
}
