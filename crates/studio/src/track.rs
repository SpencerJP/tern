//! One track as the audio thread has it: an instrument, the notes it plays and how loud it is.
//!
//! A track works from its own copy of the playhead and shares nothing it can change, so tracks can
//! later be spread over threads.

use tern_dsp::{LinearSmoother, db_to_gain};
use tern_engine::{Event, Position, Range, Transport};
use tern_session::synth::Audio;
use tern_song::{Effect, File, Id, Instrument, Played, Point, TICKS, TempoMap};

use crate::{
    chain::Chain,
    lane::{Lane, Move, Now, STEP, Target, pan_at, volume_at},
    recording::Recording,
};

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
    /// Silences it at once, tails and all.
    fn reset(&mut self) {}
    /// Has it do less work for a thinner sound.
    fn set_lean(&mut self, _lean: bool) {}
    /// Whether it has been given another sound that it cannot make yet.
    fn held(&self) -> bool {
        false
    }
    /// Whether it is silent and will stay so until a note starts.
    fn asleep(&self) -> bool;
    /// Takes new settings under whatever is sounding, if they are of its own kind, and says what will
    /// not sound as it should. `file` has the patches they name. What takes long to make is left for
    /// `build_next`. This allocates, so not while rendering.
    fn change(&mut self, _file: &File, _to: &Instrument) -> Vec<String> {
        Vec::new()
    }
    /// How many pieces are still to be made.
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

    fn reset(&mut self) {
        Audio::reset(self);
    }

    fn set_lean(&mut self, lean: bool) {
        Audio::set_lean(self, lean);
    }

    fn held(&self) -> bool {
        Audio::held(self)
    }

    fn asleep(&self) -> bool {
        Audio::asleep(self)
    }
}

/// How long a track goes unheard before it stops playing along.
const REST_SECONDS: f64 = 1.0;
/// How long it takes to get over a jump in the sound where a recording begins, ends or is cut.
const JOIN_SECONDS: f64 = 0.005;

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
    /// What the instrument, or the recording of it, goes through before its volume.
    chain: Chain,
    notes: Vec<Played>,
    /// The first note not yet started.
    next: usize,
    /// At most one for each pitch.
    sounding: [Sounding; 128],
    count: usize,
    /// The volume on each side, by the strip or by lanes.
    gains: [LinearSmoother; 2],
    /// What that came to for each sample of this block, with `heard`. `finish` turns the sound by it.
    turns: [Box<[f32]>; 2],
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
    /// Samples for which nobody could hear it. After a second it rests: it starts no more notes, so
    /// its instrument falls asleep.
    unheard: u32,
    resting: bool,
    /// What plays in place of its notes, if it is frozen. Always what they would sound like: whatever
    /// changes that drops it.
    recording: Option<Recording>,
    /// One that was dropped, to be freed elsewhere.
    spent: Option<Recording>,
    /// Its notes play again from here, and those that should be sounding have to be started.
    late: bool,
    join: Join,
    /// Its instrument has been given another sound, and starts afresh with it once it can.
    turning: bool,
    /// How much its sound is turned down to be as loud as another. That is no part of the song.
    trim: LinearSmoother,
    /// What that is to be, from when it has turned.
    trim_to: f32,
}

/// Hides the jump where one sound is cut and another begins. The new one is moved to start where the
/// old ended, and moves back in a few milliseconds. A fade in would take the edge off a drum.
#[derive(Default)]
struct Join {
    wanted: bool,
    /// The last sample on each side.
    last: [f32; 2],
    jump: [f32; 2],
    left: u32,
    length: u32,
}

impl Join {
    fn mend(&mut self, [left, right]: [&mut [f32]; 2]) {
        let ([first, ..], [second, ..]) = (&*left, &*right) else {
            return;
        };
        if std::mem::take(&mut self.wanted) {
            self.jump = [self.last[0] - first, self.last[1] - second];
            self.left = self.length;
        }
        let frames = left.len();
        for ((side, last), jump) in [left, right].into_iter().zip(&mut self.last).zip(self.jump) {
            for (sample, left) in side.iter_mut().zip((1..=self.left).rev()) {
                *sample += jump * left as f32 / self.length as f32;
            }
            *last = side.last().copied().unwrap_or(0.0);
        }
        self.left = self.left.saturating_sub(frames as u32);
    }
}

/// The largest of these samples and what came before.
pub fn loudest(before: f32, side: &[f32]) -> f32 {
    side.iter().fold(before, |most, s| most.max(s.abs()))
}

/// The lanes that a recording has in it, but not the volume and the pan.
fn knobs(lanes: &[Lane]) -> impl Iterator<Item = (Target, &[Point])> {
    let knobs = lanes
        .iter()
        .filter(|l| matches!(l.target, Target::Param(_)));
    knobs.map(|l| (l.target, l.points()))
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
        let mut trim = LinearSmoother::new(1.0);
        trim.prepare(rate, FADE_MS);
        Self {
            id,
            strip,
            left: vec![0.0; FRAMES].into(),
            right: vec![0.0; FRAMES].into(),
            instrument,
            chain: Chain::new(rate),
            notes: Vec::new(),
            next: 0,
            sounding: [Sounding {
                note: 0,
                start: 0,
                end: 0,
            }; 128],
            count: 0,
            gains,
            turns: [vec![0.0; FRAMES].into(), vec![0.0; FRAMES].into()],
            heard,
            lanes: Vec::new(),
            since: 0,
            jump: true,
            peaks: [0.0; 2],
            unheard: 0,
            resting: false,
            recording: None,
            spent: None,
            late: false,
            join: Join {
                length: ((JOIN_SECONDS * f64::from(rate)) as u32).max(1),
                ..Join::default()
            },
            turning: false,
            trim,
            trim_to: 1.0,
        }
    }

    /// Call once its instrument has been given another sound altogether. When that is ready, whatever
    /// sounds is cut, and the notes that should be sounding start again with the new one.
    pub fn turn(&mut self) {
        self.thaw();
        self.turning = true;
    }

    /// Turns what it plays up or down past its volume, for comparing sounds. If it is turning to
    /// another sound, from then on.
    pub fn set_trim(&mut self, db: f32) {
        self.trim_to = db_to_gain(db);
        if !self.turning {
            self.trim.set_target(self.trim_to);
        }
    }

    /// Starts afresh, now that the instrument has its new sound.
    fn turned(&mut self) {
        self.turning = false;
        self.instrument.reset();
        self.count = 0;
        (self.late, self.jump, self.join.wanted) = (true, true, true);
        self.trim.glide(self.trim_to, self.join.length);
    }

    /// See `Engine::set_lean`.
    pub fn set_lean(&mut self, lean: bool) {
        self.instrument.set_lean(lean);
    }

    /// Plays a recording of itself from now on, until something changes what it would sound like.
    /// Keys that someone plays still sound. False, and it does not, while someone has a knob that
    /// automation moves in the recording.
    pub fn freeze(&mut self, recording: Recording, playing: bool) -> bool {
        let mut lanes = self.lanes.iter();
        if lanes.any(|l| l.taken && matches!(l.target, Target::Param(_))) {
            self.spent = Some(recording);
            return false;
        }
        self.spent = self.recording.replace(recording);
        if playing {
            // The recording has the tails too.
            self.count = 0;
            self.instrument.reset();
            self.join.wanted = true;
        }
        true
    }

    /// Plays its notes again.
    pub fn thaw(&mut self) {
        if let Some(recording) = self.recording.take() {
            self.spent = Some(recording);
            (self.late, self.jump, self.join.wanted) = (true, true, true);
        }
    }

    pub fn frozen(&self) -> bool {
        self.recording.is_some()
    }

    /// The recording it no longer plays, for freeing where there is time to.
    pub fn take_spent(&mut self) -> Option<Recording> {
        self.spent.take()
    }

    pub fn asleep(&self) -> bool {
        self.instrument.asleep() && self.chain.asleep()
    }

    /// Gives it other effects, as `Chain::change`. They are not in a recording of it.
    pub fn set_effects(&mut self, effects: &[Effect]) -> Vec<String> {
        let (warnings, turned) = self.chain.change(effects);
        for (effect, param) in turned {
            self.take_over(Target::Effect(effect, param));
        }
        warnings
    }

    /// A parameter of one of its effects, as `Chain::param`.
    pub fn effect_param(&self, effect: Id, name: &str) -> Option<(usize, Range)> {
        self.chain.param(effect, name)
    }

    /// Gives its instrument new settings, as `Source::change`.
    pub fn change(&mut self, file: &File, to: &Instrument) -> Vec<String> {
        // A recording of it is of those it had.
        self.thaw();
        self.instrument.change(file, to)
    }

    /// How many pieces of its instrument and its effects are still to be made.
    pub fn pending(&self) -> usize {
        self.instrument.pending() + self.chain.pending()
    }

    /// Makes one of them, as `Source::build_next`.
    pub fn build_next(&mut self) -> Option<Vec<String>> {
        let built = self.instrument.build_next();
        built.or_else(|| self.chain.build_next().then(Vec::new))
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
                Target::Param(_) | Target::Effect(..) => continue,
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
        // The volume and the pan are not in a recording.
        if !knobs(&self.lanes).eq(knobs(&lanes)) {
            self.thaw();
        }
        let old = std::mem::replace(&mut self.lanes, lanes);
        for lane in &old {
            if self.lanes.iter().any(|l| l.target == lane.target) {
                continue;
            }
            match lane.target {
                Target::Param(param) => self.instrument.release(param),
                Target::Effect(effect, param) => self.chain.release(effect, param),
                Target::Volume | Target::Pan => {}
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
            Target::Param(param) => {
                self.instrument.release(param);
                self.thaw();
            }
            Target::Effect(effect, param) => self.chain.release(effect, param),
            Target::Volume | Target::Pan => self.level(),
        }
        true
    }

    /// Has the lanes move again what was taken over.
    pub fn give_back(&mut self) {
        for lane in &mut self.lanes {
            self.jump |= std::mem::take(&mut lane.taken);
        }
    }

    /// Sends everything that is automated to where it is to be at the end of this step, which starts at
    /// sample `from` of the block.
    fn steer(&mut self, clock: &Clock, from: usize) {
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
            quiet: self.asleep(),
        };
        // The volume and the pan come to one thing, the gain on each side.
        let mut strip = self.strip;
        let mut both: [Option<(Strip, u32)>; 2] = [None, None];
        let mut rest = 0;
        let idle = self.resting || self.recording.is_some();
        for lane in &mut self.lanes {
            if idle && matches!(lane.target, Target::Param(_)) {
                continue;
            }
            let moves = lane.step(&now);
            if let Target::Param(param) = lane.target {
                for Move { to, samples } in moves.into_iter().flatten() {
                    let value = lane.real(to);
                    self.instrument.automate(param, value, samples);
                }
                continue;
            }
            if let Target::Effect(effect, param) = lane.target {
                for Move { to, samples } in moves.into_iter().flatten() {
                    let value = lane.real(to);
                    self.chain.automate(from, effect, param, value, samples);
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
        self.thaw();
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
        self.late = false;
        self.join.wanted |= self.recording.is_some();
    }

    /// Starts the notes that would be sounding by now, had it played along.
    fn catch_up(&mut self, clock: &Clock) {
        self.silence();
        self.next = first_from(&self.notes, clock);
        let now = clock.map.moment(clock.at, clock.rate).beats * f64::from(TICKS);
        for i in 0..self.next {
            if let Some(&note) = self.notes.get(i).filter(|n| f64::from(n.end) > now) {
                self.start(note);
            }
        }
    }

    /// Starts and stops playing along, by whether anyone can hear it.
    fn attend(&mut self, clock: &Clock, frames: usize) {
        if self.heard.target() > 0.0 || self.heard.current() > 0.0 {
            self.unheard = 0;
            if std::mem::take(&mut self.resting) {
                (self.late, self.jump) = (true, true);
            }
        } else if !self.resting {
            self.unheard = self.unheard.saturating_add(frames as u32);
            if f64::from(self.unheard) >= REST_SECONDS * clock.rate {
                self.resting = true;
                self.silence();
            }
        }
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
        while let Some(&note) = self.notes.get(self.next)
            && due(note.at)
        {
            self.next += 1;
            self.start(note);
        }
    }

    fn start(&mut self, played: Played) {
        let Played {
            at,
            end,
            velocity,
            note,
            pitch,
        } = played;
        let ringing = &self.sounding[..self.count];
        if let Some(same) = ringing.iter().position(|s| s.note == note) {
            self.stop(same);
        }
        // Always so for a compiled list; checked because the list may come from outside.
        if note > 127 || self.count == self.sounding.len() {
            return;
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

    /// The sample of the next thing to act on.
    fn next_event(&self, clock: &Clock) -> Option<u64> {
        let ends = self.sounding[..self.count].iter().map(|s| s.end);
        let tick = ends.chain(self.notes.get(self.next).map(|n| n.at)).min()?;
        Some(clock.map.sample(tick, clock.rate))
    }

    /// Fills the start of `left` and `right`, `frames` samples of them, at most `FRAMES`, with its sound
    /// before its effects and its volume. Another track can listen to that, once all of them have come this far.
    /// `finish` does the rest.
    pub fn render(&mut self, mut clock: Clock, frames: usize) {
        let frames = frames.min(FRAMES);
        let turns = self.turning && !self.instrument.held();
        self.instrument.begin();
        if turns {
            self.turned();
        }
        self.attend(&clock, frames);
        let idle = self.resting || self.recording.is_some();
        let mut done = 0;
        while done < frames {
            let mut most = frames - done;
            let moment = clock.map.moment(clock.at, clock.rate);
            let mut transport = Transport {
                tempo: moment.bpm as f32,
                playing: clock.playing,
                position: None,
            };
            self.chain.set_tempo(done, transport.tempo);
            if !self.lanes.is_empty() {
                // First, so that a note that starts here starts with the right sound.
                if self.since == 0 || self.jump {
                    self.steer(&clock, done);
                }
                most = most.min((STEP - self.since) as usize);
            }
            if clock.playing {
                if let Some(change) = clock.map.next_change(clock.at, clock.rate) {
                    let until = change.saturating_sub(clock.at).max(1);
                    most = most.min(usize::try_from(until).unwrap_or(usize::MAX));
                }
                if !idle {
                    if std::mem::take(&mut self.late) {
                        self.catch_up(&clock);
                    }
                    self.act(&clock);
                }
                transport.position = Some(Position {
                    beats: moment.beats,
                    seconds: moment.seconds,
                });
                if let Some(event) = self.next_event(&clock).filter(|_| !idle) {
                    let until = event.saturating_sub(clock.at).max(1);
                    most = most.min(usize::try_from(until).unwrap_or(usize::MAX));
                }
            }
            let (at, playing) = (clock.at, clock.playing);
            let (moved, back) = clock.advance(most);
            let part = done..done + moved;
            let out = [&mut self.left[part.clone()], &mut self.right[part.clone()]];
            self.instrument.render(out, &transport);
            let [left, right] = [&mut self.left[part.clone()], &mut self.right[part.clone()]];
            if let Some(recording) = self.recording.as_ref().filter(|_| playing && !self.resting) {
                recording.add(at, left, right);
            }
            self.join.mend([left, right]);
            self.turn_by(part);
            self.since = (self.since + moved as u32) % STEP;
            done += moved;
            if back {
                self.seek(&clock);
            }
        }
        self.instrument.end();
    }

    /// Works out how loud a part of this block is to be. Lanes move that at the same moments as the
    /// instrument, so it is done along with it.
    fn turn_by(&mut self, part: std::ops::Range<usize>) {
        let mut after = self.heard;
        for (turns, gain) in self.turns.iter_mut().zip(&mut self.gains) {
            let turns = &mut turns[part.clone()];
            let mut heard = self.heard;
            let still = |s: &LinearSmoother| s.current() == s.target();
            if still(gain) && still(&heard) {
                turns.fill(gain.target() * heard.target());
            } else {
                turns.fill_with(|| gain.advance(1) * heard.advance(1));
            }
            after = heard;
        }
        self.heard = after;
        if self.trim.current() == 1.0 && self.trim.target() == 1.0 {
            return;
        }
        let [left, right] = &mut self.turns;
        let sides = left[part.clone()].iter_mut().zip(&mut right[part]);
        for (left, right) in sides {
            let trim = self.trim.advance(1);
            *left *= trim;
            *right *= trim;
        }
    }

    /// Puts what `render` made through its effects and turns it to its volume, and notes how loud that is. `frames` must be the same.
    pub fn finish(&mut self, frames: usize) {
        let frames = frames.min(FRAMES);
        self.chain
            .process(&mut self.left[..frames], &mut self.right[..frames]);
        let sides = [&mut self.left, &mut self.right];
        for ((side, turns), peak) in sides.into_iter().zip(&self.turns).zip(&mut self.peaks) {
            let side = &mut side[..frames];
            side.iter_mut().zip(turns).for_each(|(s, turn)| *s *= turn);
            *peak = loudest(*peak, side);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A steady level on both sides.
    struct Steady;

    impl Source for Steady {
        fn play(&mut self, _: Event) {}

        fn render(&mut self, sides: [&mut [f32]; 2], _: &Transport) {
            sides.into_iter().for_each(|side| side.fill(0.5));
        }

        fn asleep(&self) -> bool {
            false
        }
    }

    #[test]
    fn before_its_volume_a_track_sounds_the_same_however_loud_it_is() {
        let map = TempoMap::new(&[]);
        let clock = Clock {
            map: &map,
            rate: 48_000.0,
            playing: true,
            at: 0,
            cycle: None,
        };
        let strip = Strip {
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
        };
        let quiet = Strip {
            gain_db: -20.0,
            pan: 1.0,
            ..strip
        };
        for (strip, heard, after) in [
            (strip, true, [0.5, 0.5]),
            (quiet, true, [0.0, 0.05]),
            (strip, false, [0.0, 0.0]),
        ] {
            let mut track = Track::new(1, Box::new(Steady), strip, 48_000.0);
            track.mix(heard);
            track.mix_at_once();
            track.render(clock, 128);
            assert!(track.left[..128].iter().all(|s| *s == 0.5));
            assert_eq!(track.take_peaks(), [0.0; 2], "not known until it is done");
            track.finish(128);
            for (side, after) in [&track.left, &track.right].into_iter().zip(after) {
                assert!(side[..128].iter().all(|s| (s - after).abs() < 1e-6));
            }
            for (peak, after) in track.take_peaks().into_iter().zip(after) {
                assert!((peak - after).abs() < 1e-6);
            }
        }
    }
}
