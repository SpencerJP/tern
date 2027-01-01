//! The studio for a web page's audio thread: every track's synth, each with the session its editor
//! talks to, and the player over them all. JavaScript writes into `studio_input`, calls one of
//! these, and reads any answer from `studio_output`.
//!
//! These run between blocks on the audio thread. Playing is always safe there. What takes longest,
//! unpacking imported wavetables and recordings, is left to a worker (`builder`): `studio_job` says
//! what it should do, and the result comes back in parts.

use std::{cell::RefCell, sync::Arc, time::Duration};

use tern_engine::{TableData, layout};
use tern_protocol::{Command, InstanceInfo, LiveValue, Request, ServerMessage};
use tern_session::{Connection, Extras, Kept, Session, Target, edits, synth::Synth};
use tern_song::{Effect, File, Id, Played, TempoMap, lanes_from_bytes, tempos_from_bytes};

use crate::{
    Lane, Player, Sounds, Strip, Target as Moved, builder, load::add_with, open,
    recording::Recording,
};

/// The browser's block.
const BLOCK: usize = 128;
/// How long after the last edit a sound is saved, so that it is not in the middle of a drag.
const QUIET: Duration = Duration::from_secs(1);
/// Blocks for a removed track to fade out in, enough at any rate.
const FADE: u32 = 10;
/// Looks for news between two times that automated knobs are told their numbers. Their dials move
/// at every look; the numbers have the whole editor drawn again.
const NUMBERS_EVERY: u32 = 8;
/// Longest input: a song with patches, some with large wavetables.
const LONGEST: usize = 1 << 26;

/// A track's synth as its editor sees it.
struct Desk {
    track: Id,
    synth: Arc<Synth>,
    session: Session,
    client: Connection,
    /// When the sound was last edited, if it has not been saved since.
    edited: Option<Duration>,
    /// Requests to see a table that is still being built.
    looks: Vec<String>,
    shown: Shown,
}

/// What the editor has been told of automation.
#[derive(Default)]
struct Shown {
    /// Where the synth last said modulation has its knobs.
    live: Vec<LiveValue>,
    /// Where automation has them, by parameter: as dials, and as numbers.
    dials: Vec<(usize, f32)>,
    numbers: Vec<(usize, f32)>,
    looks: u32,
}

impl Shown {
    /// Has the editor's knobs follow automation. `now` is where it has each parameter that it
    /// moves, and `own` the value that a parameter has without it.
    fn follow(
        &mut self,
        news: &mut Vec<ServerMessage>,
        now: Vec<(usize, f32)>,
        own: impl Fn(&str) -> Option<f32>,
    ) {
        let id = |index: usize| layout().params.get(index).map(|p| p.id.clone());
        let mut moved = now != self.dials;
        news.retain(|message| match message {
            ServerMessage::Live { values } => {
                self.live.clone_from(values);
                moved = true;
                false
            }
            _ => true,
        });
        if moved {
            let mut values = self.live.clone();
            for (index, value) in &now {
                // Modulation starts from where automation is, so it knows better.
                if let Some(id) = id(*index)
                    && !values.iter().any(|v| v.id == id)
                {
                    values.push(LiveValue { id, value: *value });
                }
            }
            news.push(ServerMessage::Live { values });
        }
        for (index, _) in &self.numbers {
            // Its own again.
            if !now.iter().any(|(i, _)| i == index)
                && let Some(id) = id(*index)
                && let Some(value) = own(&id)
            {
                news.push(ServerMessage::Changed { id, value });
            }
        }
        self.numbers
            .retain(|(i, _)| now.iter().any(|(n, _)| n == i));
        self.looks += 1;
        if self.looks >= NUMBERS_EVERY {
            self.looks = 0;
            for (index, value) in now.iter().filter(|n| !self.numbers.contains(n)) {
                if let Some(id) = id(*index) {
                    let value = *value;
                    news.push(ServerMessage::Changed { id, value });
                }
            }
            self.numbers.clone_from(&now);
        }
        self.dials = now;
    }
}

impl Desk {
    fn waiting(&self) -> bool {
        self.synth.extras().is_some_and(Extras::waiting)
    }
}

/// What the worker is doing.
struct Job {
    number: u32,
    track: Id,
    /// What the track's synth calls it.
    id: u64,
}

/// A result of which some has come.
struct Arriving {
    number: u32,
    /// In bytes.
    length: usize,
    data: TableData,
}

struct Page {
    rate: f32,
    /// The drum sounds, made once before anything plays.
    sounds: Arc<Sounds>,
    player: Player,
    desks: Vec<Desk>,
    /// Removed tracks that are fading out, and the blocks they have left.
    leaving: Vec<(Id, u32)>,
    /// Saved presets, shared by every track.
    kept: Kept,
    /// Whether there is a worker.
    elsewhere: bool,
    lean: bool,
    jobs: Vec<Job>,
    last_job: u32,
    arriving: Option<Arriving>,
    /// A recording of a track, of which some has come.
    recording: Option<(Id, Recording)>,
    /// The lanes that the page knows someone has taken over from.
    taken: Vec<Id>,
    input: Vec<u8>,
    output: Vec<u8>,
    left: [f32; BLOCK],
    right: [f32; BLOCK],
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// The usual value before `studio_start`.
fn with<T: Default>(act: impl FnOnce(&mut Page) -> T) -> T {
    PAGE.with_borrow_mut(|page| page.as_mut().map(act))
        .unwrap_or_default()
}

fn info(track: Id) -> InstanceInfo {
    InstanceInfo {
        id: format!("studio-{track}"),
        product: "Tern".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        branch: String::new(),
        commit: String::new(),
        worktree: String::new(),
    }
}

impl Page {
    fn open(&mut self, text: &str) -> Result<Vec<String>, String> {
        let (file, mut warnings) = File::parse(text)?;
        let loaded = open(&file, self.rate, self.elsewhere, &self.sounds);
        warnings.extend(loaded.warnings);
        self.player = loaded.player;
        self.player.set_lean(self.lean);
        self.recording = None;
        self.leaving.clear();
        self.jobs.clear();
        self.desks.clear();
        self.seat(loaded.synths);
        Ok(warnings)
    }

    /// Adds the tracks of a song file to those there are.
    fn add(&mut self, text: &str) -> Result<Vec<String>, String> {
        let (file, mut warnings) = File::parse(text)?;
        for track in &file.song.tracks {
            // Undo can bring one back before it has quite gone.
            self.leaving.retain(|(id, _)| *id != track.id);
            self.forget(track.id);
            drop(self.player.remove_track(track.id));
        }
        let later = self.player.playing();
        let (player, rate) = (&mut self.player, self.rate);
        let (synths, more) = add_with(player, &file, rate, self.elsewhere, &self.sounds, later);
        warnings.extend(more);
        self.seat(synths);
        Ok(warnings)
    }

    /// Has a track play its notes, and not a recording of what they were.
    fn thaw(&mut self, track: Id) {
        self.recording.take_if(|(id, _)| *id == track);
        self.player.thaw(track);
        self.sweep();
    }

    /// Frees the recordings that are no longer played.
    fn sweep(&mut self) {
        while let Some(old) = self.player.take_spent() {
            drop(old);
        }
    }

    fn forget(&mut self, track: Id) {
        self.recording.take_if(|(id, _)| *id == track);
        self.desks.retain(|d| d.track != track);
        self.jobs.retain(|job| job.track != track);
    }

    /// Gives a result to the synth that wants it, if that is still there. Returns what went wrong.
    fn deliver(&mut self, number: u32, data: TableData) -> Option<String> {
        let at = self.jobs.iter().position(|job| job.number == number)?;
        let job = self.jobs.swap_remove(at);
        let desk = self.desks.iter().find(|d| d.track == job.track)?;
        desk.synth.extras()?.finish(job.id, data).err()
    }

    /// Has a track's synth make the sound of another patch. Its editor cannot undo that, or anything
    /// from before: the song can.
    fn turn(&mut self, track: Id, patch: &str) -> Result<Vec<String>, String> {
        let desk = self.desks.iter_mut().find(|d| d.track == track);
        let desk = desk.ok_or("there is no such track")?;
        let warnings = desk.synth.load(patch)?;
        let presets = Box::new(self.kept.clone());
        desk.session = Session::new(info(track), Arc::clone(&desk.synth) as _, Some(presets));
        desk.edited = None;
        self.recording.take_if(|(id, _)| *id == track);
        self.player.turn(track);
        self.sweep();
        Ok(warnings)
    }

    /// Gives each synth a session for its editor.
    fn seat(&mut self, synths: Vec<(Id, Arc<Synth>)>) {
        let desks = synths.into_iter().map(|(track, synth)| {
            let presets = Box::new(self.kept.clone());
            let session = Session::new(info(track), Arc::clone(&synth) as _, Some(presets));
            let client = session.connect();
            Desk {
                track,
                synth,
                session,
                client,
                edited: None,
                looks: Vec::new(),
                shown: Shown::default(),
            }
        });
        self.desks.extend(desks);
    }

    /// Gives a track's instrument the settings that a file of that track alone has.
    fn change(&mut self, track: Id, text: &str) -> Result<Vec<String>, String> {
        let (file, mut warnings) = File::parse(text)?;
        if let Some(found) = file.song.tracks.iter().find(|t| t.id == track) {
            self.thaw(track);
            let more = self.player.change(track, &file);
            warnings.extend(more.iter().map(|w| format!("{}: {w}", found.title())));
        }
        self.finish(&mut warnings);
        Ok(warnings)
    }

    /// Makes all that is still to be made, if there is no sound to interrupt.
    fn finish(&mut self, warnings: &mut Vec<String>) {
        while !self.player.playing()
            && let Some(more) = self.player.build_next()
        {
            warnings.extend(more);
        }
    }

    /// Gives a track these effects, as the song has them in JSON.
    fn set_effects(&mut self, track: Id, text: &[u8]) -> Result<Vec<String>, String> {
        let effects: Vec<Effect> = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        let mut warnings = self.player.set_effects(track, &effects);
        self.finish(&mut warnings);
        Ok(warnings)
    }

    /// Drops the removed tracks that have faded out.
    fn see_out(&mut self) {
        let player = &mut self.player;
        self.leaving.retain_mut(|(track, blocks)| {
            *blocks -= 1;
            if *blocks == 0 {
                drop(player.remove_track(*track));
            }
            *blocks > 0
        });
    }

    fn say(&mut self, text: &str) -> usize {
        self.output.clear();
        self.output.extend_from_slice(text.as_bytes());
        self.output.len()
    }

    /// One message to a line.
    fn tell(&mut self, messages: &[ServerMessage]) -> usize {
        self.output.clear();
        for message in messages {
            // Compact JSON has no line breaks of its own.
            if serde_json::to_writer(&mut self.output, message).is_ok() {
                self.output.push(b'\n');
            }
        }
        self.output.len()
    }

    /// The sound of a track to keep, if it was edited before `by`.
    fn sound(&mut self, track: Id, by: Duration) -> usize {
        let desk = self.desks.iter_mut().find(|d| d.track == track);
        let Some(desk) = desk.filter(|d| d.edited.is_some_and(|at| at <= by)) else {
            return 0;
        };
        desk.edited = None;
        let text = desk.synth.patch_json();
        self.say(&text)
    }
}

fn milliseconds(now: f64) -> Duration {
    Duration::from_millis(now.max(0.0) as u64)
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_start(rate: f32) {
    PAGE.set(Some(Page {
        rate,
        sounds: Arc::new(Sounds::new(rate)),
        player: Player::new(rate, TempoMap::new(&[])),
        desks: Vec::new(),
        leaving: Vec::new(),
        kept: Kept::default(),
        elsewhere: false,
        lean: false,
        jobs: Vec::new(),
        last_job: 0,
        arriving: None,
        recording: None,
        taken: Vec::new(),
        input: Vec::new(),
        output: Vec::new(),
        left: [0.0; BLOCK],
        right: [0.0; BLOCK],
    }));
}

/// Makes room for `len` bytes and says where to write them. Null before `studio_start`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_input(len: usize) -> *mut u8 {
    PAGE.with_borrow_mut(|page| match page {
        Some(page) => {
            page.input.clear();
            page.input.resize(len.min(LONGEST), 0);
            page.input.as_mut_ptr()
        }
        None => std::ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_output() -> *const u8 {
    PAGE.with_borrow(|page| {
        page.as_ref()
            .map_or(std::ptr::null(), |p| p.output.as_ptr())
    })
}

/// Takes a preset saved on an earlier visit: the input holds its name, `name` bytes of it, and then
/// its patch.
#[unsafe(no_mangle)]
pub extern "C" fn studio_keep(name: usize) {
    with(|page| {
        if let Some((name, text)) = page.input.split_at_checked(name) {
            let name = String::from_utf8_lossy(name);
            page.kept.seed(&name, &String::from_utf8_lossy(text));
        }
    });
}

/// Says whether there is a worker, which there is not at first. If it is lost, what it has not
/// finished is done here. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_elsewhere(on: bool) -> usize {
    with(|page| {
        page.elsewhere = on;
        page.jobs.clear();
        page.arriving = None;
        let mut warnings = Vec::new();
        for extras in page.desks.iter().filter_map(|d| d.synth.extras()) {
            if on {
                extras.build_elsewhere();
            } else {
                warnings.extend(extras.build_here());
            }
        }
        page.say(&warnings.join("\n"))
    })
}

/// The next job for the worker: its number, in four bytes, and then what `builder_input` takes.
/// Returns the length, or 0 if there is none.
#[unsafe(no_mangle)]
pub extern "C" fn studio_job() -> usize {
    with(|page| {
        let mut desks = page.desks.iter();
        let next = |desk: &Desk| Some((desk.track, desk.synth.extras()?.next_job()?));
        let Some((track, (id, job))) = desks.find_map(next) else {
            return 0;
        };
        page.last_job = page.last_job.wrapping_add(1);
        let number = page.last_job;
        page.jobs.push(Job { number, track, id });
        page.output.clear();
        page.output.extend_from_slice(&number.to_le_bytes());
        builder::pack(&job, &mut page.output);
        page.output.len()
    })
}

/// Takes the next part of a job's result from the input, of `length` bytes in all. `scale` is as
/// `builder_scale` says it. No bytes at all mean that it failed. Parts, because copying a large table
/// at once takes several blocks. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_result(number: u32, length: usize, scale: f32) -> usize {
    with(|page| {
        // No longer wanted.
        if page.jobs.iter().all(|job| job.number != number) {
            page.arriving = None;
            return 0;
        }
        let started = page.arriving.take().filter(|a| a.number == number);
        let mut arriving = started.unwrap_or_else(|| Arriving {
            number,
            length,
            data: if scale > 0.0 {
                TableData::Half(scale, Vec::with_capacity(length / 2))
            } else {
                TableData::Whole(Vec::with_capacity(length / 4))
            },
        });
        let come = match &mut arriving.data {
            TableData::Whole(data) => {
                let floats = page.input.as_chunks::<4>().0.iter();
                data.extend(floats.map(|bytes| f32::from_le_bytes(*bytes)));
                data.len() * 4
            }
            TableData::Half(_, data) => {
                let halves = page.input.as_chunks::<2>().0.iter();
                data.extend(halves.map(|bytes| i16::from_le_bytes(*bytes)));
                data.len() * 2
            }
        };
        if come < arriving.length {
            page.arriving = Some(arriving);
            return 0;
        }
        let warning = page.deliver(number, arriving.data);
        page.say(&warning.unwrap_or_default())
    })
}

/// Opens the song file in the input, which has its patches. Returns the length of what will not
/// sound as it should, often nothing, one thing to a line.
#[unsafe(no_mangle)]
pub extern "C" fn studio_open() -> usize {
    with(|page| {
        let text = String::from_utf8_lossy(&page.input).into_owned();
        let warnings = page.open(&text).unwrap_or_else(|error| vec![error]);
        page.say(&warnings.join("\n"))
    })
}

/// Adds the tracks of the song file in the input, which `song_track` makes. Returns as
/// `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_add() -> usize {
    with(|page| {
        let text = String::from_utf8_lossy(&page.input).into_owned();
        let warnings = page.add(&text).unwrap_or_else(|error| vec![error]);
        page.say(&warnings.join("\n"))
    })
}

/// Gives a track's instrument new settings, without cutting what sounds. The input holds what
/// `song_track` makes. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_instrument(track: Id) -> usize {
    with(|page| {
        let text = String::from_utf8_lossy(&page.input).into_owned();
        let warnings = page
            .change(track, &text)
            .unwrap_or_else(|error| vec![error]);
        page.say(&warnings.join("\n"))
    })
}

/// Gives a track the effects in the input, without cutting what sounds: a list, as the song has it. A
/// recording of the track goes on, as they are not in it. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_effects(track: Id) -> usize {
    with(|page| {
        let text = std::mem::take(&mut page.input);
        let warnings = page.set_effects(track, &text).unwrap_or_else(|e| vec![e]);
        page.say(&warnings.join("\n"))
    })
}

/// Has a track turn to the sound of the patch in the input. Ask for its unsaved sound first, with
/// `studio_flush`. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_turn(track: Id) -> usize {
    with(|page| {
        let text = String::from_utf8_lossy(&page.input).into_owned();
        let warnings = page.turn(track, &text).unwrap_or_else(|error| vec![error]);
        page.say(&warnings.join("\n"))
    })
}

/// Makes one of the pieces that instruments are waiting for, such as a drum pad's synth, if there are
/// any. Call now and then while it plays. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_build() -> usize {
    with(|page| {
        let warnings = page.player.build_next().unwrap_or_default();
        page.say(&warnings.join("\n"))
    })
}

/// Turns a track down by so many dB, past its volume, so that sounds can be compared as loud as each
/// other.
#[unsafe(no_mangle)]
pub extern "C" fn studio_trim(track: Id, db: f32) {
    with(|page| {
        if db.is_finite() {
            page.player.set_trim(track, db.min(0.0));
        }
    });
}

/// Has the next `studio_flush` say a track's sound even if nobody has edited it.
#[unsafe(no_mangle)]
pub extern "C" fn studio_touch(track: Id) {
    with(|page| {
        if let Some(desk) = page.desks.iter_mut().find(|d| d.track == track) {
            desk.edited.get_or_insert(Duration::ZERO);
        }
    });
}

/// Fades a track out and removes it. Ask for its unsaved sound first, with `studio_flush`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_remove(track: Id) {
    with(|page| {
        if page.player.silence(track) && page.leaving.iter().all(|(id, _)| *id != track) {
            page.leaving.push((track, FADE));
        }
        page.forget(track);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_strip(track: Id, gain_db: f32, pan: f32, mute: bool, solo: bool) {
    with(|page| {
        if gain_db.is_finite() && pan.is_finite() {
            let strip = Strip {
                gain_db,
                pan,
                mute,
                solo,
            };
            page.player.set_strip(track, strip);
        }
    });
}

/// Makes ready for an editor to be opened on a track: it is told everything from the start.
#[unsafe(no_mangle)]
pub extern "C" fn studio_choose(track: Id) {
    with(|page| {
        if let Some(desk) = page.desks.iter_mut().find(|d| d.track == track) {
            desk.client = desk.session.connect();
            desk.looks.clear();
            desk.shown = Shown::default();
        }
    });
}

/// How loud each track has been since the last call, and then the whole mix as track 0. Each is
/// three 32-bit numbers: the ID, and the peaks on the left and right as floats. Returns the length.
#[unsafe(no_mangle)]
pub extern "C" fn studio_levels() -> usize {
    with(|page| {
        let output = &mut page.output;
        output.clear();
        page.player.take_peaks(|track, [left, right]| {
            for word in [track, left.to_bits(), right.to_bits()] {
                output.extend_from_slice(&word.to_le_bytes());
            }
        });
        output.len()
    })
}

/// Gives a track the notes in the input, as `song_played` says them.
#[unsafe(no_mangle)]
pub extern "C" fn studio_notes(track: Id) {
    with(|page| {
        let notes = Played::from_bytes(&page.input);
        drop(page.player.swap_notes(track, notes));
        page.sweep();
    });
}

/// Gives a track the automation in the input, as `song_lanes` says it. Returns as `studio_open`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_lanes(track: Id) -> usize {
    with(|page| {
        let lanes = lanes_from_bytes(&page.input);
        let (lanes, warnings) = page.player.read_lanes(track, &lanes);
        drop(page.player.swap_lanes(track, lanes));
        page.sweep();
        page.say(&warnings.join("\n"))
    })
}

/// Has the synths do less work, for a thinner sound, or not.
#[unsafe(no_mangle)]
pub extern "C" fn studio_lean(on: bool) {
    with(|page| {
        page.lean = on;
        page.player.set_lean(on);
    });
}

/// Takes part `number` of a recording of a track, from 0, which is what one `bounce_pack` gave. After
/// the `last` the track plays that. Returns 1 if it does, and 2 if it cannot, as its sound has been
/// changed since. Parts, because copying all of it at once takes many blocks.
#[unsafe(no_mangle)]
pub extern "C" fn studio_record(track: Id, number: u32, last: bool) -> u32 {
    with(|page| {
        if number == 0 {
            page.recording = Some((track, Recording::default()));
        }
        let mut whole = page.recording.take_if(|(id, _)| *id == track);
        let good = whole.as_mut().is_some_and(|(_, r)| r.take(&page.input));
        let Some((_, recording)) = whole.filter(|_| good) else {
            return if last { 2 } else { 0 };
        };
        if !last {
            page.recording = Some((track, recording));
            return 0;
        }
        // The page has yet to hear of this.
        let mut desks = page.desks.iter();
        let edited = desks.any(|d| d.track == track && d.edited.is_some());
        let plays = !edited && page.player.freeze(track, recording);
        page.sweep();
        if plays { 1 } else { 2 }
    })
}

/// Has a track play its notes again.
#[unsafe(no_mangle)]
pub extern "C" fn studio_thaw(track: Id) {
    with(|page| page.thaw(track));
}

/// Gives the song the tempos in the input, as `song_tempo` says them.
#[unsafe(no_mangle)]
pub extern "C" fn studio_tempo() {
    with(|page| {
        let mut tempos = tempos_from_bytes(&page.input);
        tempos.retain(|t| t.bpm.is_finite());
        drop(page.player.swap_tempo(TempoMap::new(&tempos)));
        page.sweep();
    });
}

/// Has automation move again what was taken over from it by hand. Playing does too.
#[unsafe(no_mangle)]
pub extern "C" fn studio_give_back() {
    with(|page| page.player.give_back());
}

/// The lanes that someone has taken over from, if they are others than at the last call: how many,
/// and then their IDs, as 32-bit numbers. Returns the length.
#[unsafe(no_mangle)]
pub extern "C" fn studio_taken() -> usize {
    with(|page| {
        if page.player.taken().eq(page.taken.iter().copied()) {
            return 0;
        }
        page.taken.clear();
        page.taken.extend(page.player.taken());
        page.output.clear();
        let count = page.taken.len() as u32;
        for word in std::iter::once(&count).chain(&page.taken) {
            page.output.extend_from_slice(&word.to_le_bytes());
        }
        page.output.len()
    })
}

/// The part to repeat, in ticks. The same number twice for none.
#[unsafe(no_mangle)]
pub extern "C" fn studio_loop(start: u32, end: u32) {
    with(|page| page.player.set_cycle(Some((start, end))));
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_play() {
    with(|page| page.player.play());
}

/// Plays after this many bars of metronome.
#[unsafe(no_mangle)]
pub extern "C" fn studio_count_in(bars: u32) {
    with(|page| page.player.count_in(bars.min(8)));
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_metronome(on: bool) {
    with(|page| page.player.set_metronome(on));
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_stop() {
    with(|page| page.player.stop());
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_seek(tick: u32) {
    with(|page| page.player.seek(tick));
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_playing() -> bool {
    with(|page| page.player.playing())
}

/// Where the playhead is, in quarter notes. While it counts in, this is below where it will start.
#[unsafe(no_mangle)]
pub extern "C" fn studio_beat() -> f64 {
    with(|page| page.player.beats())
}

/// How much of a count-in is left, in quarter notes.
#[unsafe(no_mangle)]
pub extern "C" fn studio_waiting() -> f64 {
    with(|page| page.player.waiting())
}

/// Does what the message in the input asks of a track's synth. Returns the length of the reply.
#[unsafe(no_mangle)]
pub extern "C" fn studio_receive(track: Id, now_ms: f64) -> usize {
    with(|page| {
        let text = String::from_utf8_lossy(&page.input);
        let request = serde_json::from_str::<Request>(&text);
        let Some(desk) = page.desks.iter_mut().find(|d| d.track == track) else {
            // A drum track has no editor, and its keys strike its pads.
            match request.map(|r| r.command) {
                Ok(Command::NoteOn { note, velocity }) => page.player.key(track, note, velocity),
                Ok(Command::NoteOff { note }) => page.player.key(track, note, 0.0),
                _ => {}
            }
            return 0;
        };
        let now = milliseconds(now_ms);
        let command = request.as_ref().ok().map(|r| &r.command);
        if matches!(command, Some(Command::ViewTable { .. })) && desk.waiting() {
            desk.looks.push(text.into_owned());
            return 0;
        }
        let reply = desk.session.receive(&mut desk.client, &text, now);
        if command.is_some_and(edits) && !matches!(reply, ServerMessage::Error { .. }) {
            desk.edited = Some(now);
            if let Some(Command::Set { id, .. }) = command
                && let Some(index) = layout().index_of(id)
            {
                page.player.take_over(track, Moved::Param(index));
            }
            page.thaw(track);
        }
        page.tell(&[reply])
    })
}

/// Returns the length of what a track's synth has to tell, often nothing.
#[unsafe(no_mangle)]
pub extern "C" fn studio_changes(track: Id) -> usize {
    with(|page| {
        let Some(desk) = page.desks.iter_mut().find(|d| d.track == track) else {
            return 0;
        };
        let mut news = desk.session.changes(&mut desk.client);
        if !desk.looks.is_empty() && !desk.waiting() {
            for text in std::mem::take(&mut desk.looks) {
                let reply = desk
                    .session
                    .receive(&mut desk.client, &text, Duration::ZERO);
                news.push(reply);
            }
        }
        let lanes = page.player.lanes(track).iter();
        let now = lanes.filter(|l| !l.taken).filter_map(Lane::param).collect();
        let synth = &desk.synth;
        desk.shown.follow(&mut news, now, |id| synth.value(id));
        page.tell(&news)
    })
}

/// Returns the length of the presets to save or delete, often nothing: `[[name, patch or null]]`.
#[unsafe(no_mangle)]
pub extern "C" fn studio_saves() -> usize {
    with(|page| {
        let changes = page.kept.changes();
        if changes.is_empty() {
            return 0;
        }
        serde_json::to_string(&changes).map_or(0, |text| page.say(&text))
    })
}

/// Returns the length of a track's patch to save, or nothing if it has no edit that has settled.
#[unsafe(no_mangle)]
pub extern "C" fn studio_autosave(track: Id, now_ms: f64) -> usize {
    with(|page| {
        let by = milliseconds(now_ms).checked_sub(QUIET);
        by.map_or(0, |by| page.sound(track, by))
    })
}

/// As `studio_autosave` without the wait, for when the page is being left.
#[unsafe(no_mangle)]
pub extern "C" fn studio_flush(track: Id) -> usize {
    with(|page| page.sound(track, Duration::MAX))
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_render() {
    with(|page| {
        page.player.render(&mut page.left, &mut page.right);
        page.see_out();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_left() -> *const f32 {
    PAGE.with_borrow(|page| page.as_ref().map_or(std::ptr::null(), |p| p.left.as_ptr()))
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_right() -> *const f32 {
    PAGE.with_borrow(|page| page.as_ref().map_or(std::ptr::null(), |p| p.right.as_ptr()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn give(bytes: &[u8]) {
        studio_input(bytes.len());
        with(|page| page.input.copy_from_slice(bytes));
    }

    fn said(len: usize) -> String {
        with(|page| String::from_utf8_lossy(&page.output[..len]).into_owned())
    }

    fn ask(track: Id, text: &str, now: f64) -> String {
        give(text.as_bytes());
        said(studio_receive(track, now))
    }

    fn loudest(blocks: usize) -> f32 {
        (0..blocks)
            .map(|_| {
                studio_render();
                with(|page| page.left.iter().fold(0.0f32, |m, s| m.max(s.abs())))
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_recording_from_before_a_change_is_not_played() {
        use crate::bounce;
        studio_start(48_000.0);
        give(SONG.as_bytes());
        assert_eq!(said(studio_open()), "");
        let input = bounce::bounce_input(SONG.len());
        // As the page does, through its memory.
        unsafe { std::slice::from_raw_parts_mut(input, SONG.len()) }
            .copy_from_slice(SONG.as_bytes());
        assert!(bounce::bounce_stem(48_000.0));
        let mut parts = Vec::new();
        while bounce::bounce_progress() >= 0.0 {
            let length = bounce::bounce_pack();
            let from = bounce::bounce_packed();
            parts.push(unsafe { std::slice::from_raw_parts(from, length) }.to_vec());
        }
        let record = |parts: &[Vec<u8>], first: usize, count: usize| {
            let mut says = 0;
            for (i, part) in parts.iter().enumerate().skip(first).take(count) {
                give(part);
                says = studio_record(1, i as u32, i + 1 == parts.len());
            }
            says
        };
        let all = parts.len();
        let frozen = || with(|page| page.player.frozen(1));
        assert_eq!(record(&parts, 0, all), 1);
        assert!(frozen());
        // Playing a key changes nothing.
        let key = r#"{"seq":1,"type":"note.on","note":60,"velocity":1}"#;
        ask(1, key, 0.0);
        assert!(frozen() && loudest(20) > 0.01);
        let knob = r#"{"seq":2,"type":"set","id":"filter1.cutoff","value":500}"#;
        ask(1, knob, 0.0);
        assert!(!frozen());
        // The page has not been told of the change, so this is of the sound before it.
        assert_eq!(record(&parts, 0, all), 2);
        assert!(!frozen());
        studio_flush(1);
        assert_eq!(record(&parts, 0, all), 1);
        // Nor is one played that was on its way in when its track changed.
        studio_thaw(1);
        assert_eq!(record(&parts, 0, 1), 0);
        ask(1, knob, 0.0);
        studio_flush(1);
        assert_eq!(record(&parts, 1, all), 2);
        give(&[1, 2, 3]);
        assert_eq!(studio_record(1, 0, true), 2);
        assert_eq!(studio_record(99, 0, true), 2);
    }

    #[test]
    fn tables_are_built_by_the_worker_while_the_old_sound_plays_on() {
        use tern_engine::UserTable;
        let give_table = |(table, scale): &(Vec<u8>, f32), number: u32, length: usize| {
            give(table);
            said(studio_result(number, length, *scale))
        };
        let job = || {
            let length = studio_job();
            let bytes = with(|page| page.output[..length].to_vec());
            let (number, data) = bytes.split_first_chunk::<4>()?;
            Some((u32::from_le_bytes(*number), builder::run(data)))
        };
        let wave = [0.0, 1.0, 0.0, -1.0];
        let good = UserTable::from_samples("good", &wave).unwrap().data;
        let load = |data: &str| {
            let command = format!(
                r#"{{"seq":7,"type":"wavetable.load","osc":"osc1","name":"mine","data":"{data}"}}"#
            );
            assert!(ask(2, &command, 0.0).contains("\"ok\""), "{command}");
        };
        let look = r#"{"seq":8,"type":"wavetable.view","osc":"osc1"}"#;

        studio_start(48_000.0);
        studio_elsewhere(true);
        give(SONG.as_bytes());
        assert_eq!(said(studio_open()), "");
        assert!(job().is_none());
        studio_choose(2);
        ask(
            2,
            r#"{"seq":1,"type":"note.on","note":60,"velocity":1}"#,
            0.0,
        );
        assert!(loudest(20) > 0.01);

        load(&good);
        ask(
            2,
            r#"{"seq":2,"type":"set","id":"osc1.type","value":2}"#,
            0.0,
        );
        let (number, table) = job().unwrap();
        assert!(job().is_none());
        // A picture of it waits until there is one.
        assert_eq!(ask(2, look, 0.0), "");
        assert!(loudest(20) > 0.01);
        let (table, scale) = table;
        // In half the room.
        assert!(scale > 0.0);
        let (first, second) = table.split_at(table.len() / 6 * 2);
        let [first, second] = [first, second].map(|part| (part.to_vec(), scale));
        assert_eq!(give_table(&first, number, table.len()), "");
        assert!(loudest(5) > 0.01 && !said(studio_changes(2)).contains("\"table\""));
        assert_eq!(give_table(&second, number, table.len()), "");
        assert!(said(studio_changes(2)).contains("\"seq\":8"));
        assert!(loudest(20) > 0.01);

        // Nor does it turn to another patch before that has its table, and then its key has ended.
        studio_touch(2);
        let mine = said(studio_flush(2));
        assert!(mine.contains(&good) && studio_flush(2) == 0);
        let key = r#"{"seq":3,"type":"note.on","note":60,"velocity":1}"#;
        give(br#"{"format":1,"name":"Plain"}"#);
        assert_eq!(said(studio_turn(2)), "");
        assert!(job().is_none());
        loudest(20);
        ask(2, key, 0.0);
        assert!(loudest(20) > 0.01);
        give(mine.as_bytes());
        assert_eq!(said(studio_turn(2)), "");
        let (number, table) = job().unwrap();
        assert!(loudest(20) > 0.01);
        assert_eq!(give_table(&table, number, table.0.len()), "");
        loudest(5);
        assert_eq!(loudest(20), 0.0);
        ask(2, key, 0.0);
        assert!(loudest(20) > 0.01);

        // One that is damaged says so, and leaves nothing waiting.
        load("AAAA");
        let (number, table) = job().unwrap();
        assert!(give_table(&table, number, 0).contains("damaged"));
        // Without the worker it is all done here, and a late answer is nothing to it.
        load(&good);
        let (number, table) = job().unwrap();
        assert_eq!(said(studio_elsewhere(false)), "");
        assert_eq!(give_table(&table, number, table.0.len()), "");
        assert!(ask(2, look, 0.0).contains("\"seq\":8"));
        // Nor is one for a track that has gone.
        studio_elsewhere(true);
        load(&good);
        let (number, table) = job().unwrap();
        studio_remove(2);
        assert_eq!(give_table(&table, number, table.0.len()), "");
    }

    const SONG: &str = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],
        "loop":{"start":0,"end":1920,"on":true},"tracks":[
        {"id":1,"instrument":{"kind":"tern","patch":"factory/Felt Keys"}},
        {"id":2,"instrument":{"kind":"tern","patch":"mine"}}]},
        "patches":{"mine":{"format":1,"name":"Mine"}}}"#;

    #[test]
    fn effects_are_given_as_the_song_has_them() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        assert_eq!(said(studio_open()), "");
        let effects = |text: &str| {
            give(text.as_bytes());
            said(studio_effects(1))
        };
        let gate =
            r#"[{"id":9,"kind":"fx","effect":"distortion","on":true,"params":{"drive":30}}]"#;
        assert_eq!(effects(gate), "");
        // It waits for none while nothing plays.
        assert!(with(|page| page.player.pending() == 0));
        studio_play();
        let two = gate.replace(
            "}}]",
            r#"}},{"id":10,"kind":"fx","effect":"reverb","on":true}]"#,
        );
        assert_eq!(effects(&two), "");
        assert!(with(|page| page.player.pending() > 0));
        assert_eq!(said(studio_build()), "");
        assert!(with(|page| page.player.pending() == 0));
        assert!(effects(r#"[{"id":9,"kind":"fx","effect":"shiny","on":true}]"#).contains("shiny"));
        assert_ne!(effects("nonsense"), "");
        assert_eq!(effects("[]"), "");
        // One of a track that is gone is nothing to fall over.
        give(b"[]");
        studio_effects(77);
    }

    #[test]
    fn a_page_opens_a_song_plays_it_and_changes_its_notes() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        assert_eq!(said(studio_open()), "");
        studio_play();
        assert_eq!(loudest(50), 0.0);
        let note = Played {
            at: 960,
            end: 1900,
            velocity: 1.0,
            note: 60,
            pitch: 0,
        };
        give(&note.to_bytes());
        studio_notes(2);
        assert!(loudest(400) > 0.01);
        assert!(studio_playing());
        // It went round at two beats.
        assert!(studio_beat() < 2.0);
        studio_stop();
        studio_seek(960);
        assert_eq!(studio_beat(), 1.0);
        give(b"nonsense");
        assert!(said(studio_open()).contains("not a song file"));
    }

    #[test]
    fn what_the_editor_did_before_a_turn_is_not_for_it_to_undo() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        studio_choose(2);
        let set = r#"{"seq":1,"type":"set","id":"filter1.cutoff","value":500}"#;
        let undo = r#"{"seq":2,"type":"undo"}"#;
        ask(2, set, 0.0);
        assert!(said(studio_changes(2)).contains(r#""undo":1"#));
        assert!(said(studio_flush(2)).contains("500"));
        give(br#"{"format":1,"name":"Other"}"#);
        assert_eq!(said(studio_turn(2)), "");
        let news = said(studio_changes(2));
        assert!(news.contains(r#""undo":0"#) && news.contains("Other"));
        assert!(ask(2, undo, 0.0).contains("nothing to undo"));
        give(b"nonsense");
        assert_ne!(said(studio_turn(2)), "");
        assert!(ask(2, r#"{"type":"describe"}"#, 0.0).contains("Other"));
        assert_ne!(said(studio_turn(9)), "");
    }

    #[test]
    fn a_knob_follows_automation_until_it_is_turned() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        studio_choose(2);
        let lane = tern_song::Lane {
            id: 40,
            target: tern_song::Target::Param {
                param: "master.gain".into(),
            },
            points: [(0, 0.0), (1920, 0.5)]
                .map(|(at, value)| tern_song::Point { at, value })
                .to_vec(),
        };
        give(&tern_song::lanes_to_bytes(&[lane]));
        assert_eq!(studio_lanes(2), 0);
        assert_eq!(studio_taken(), 0);
        studio_play();
        let mut news = String::new();
        let mut look = |blocks: usize| {
            loudest(blocks);
            news = said(studio_changes(2));
            news.clone()
        };
        let first = look(6);
        assert!(first.contains(r#""type":"live""#) && first.contains("master.gain"));
        assert!(!first.contains(r#""type":"changed""#), "{first}");
        let numbers: usize = (0..16)
            .map(|_| look(6).matches(r#""type":"changed""#).count())
            .sum();
        assert_eq!(numbers, 2);

        let turn = r#"{"seq":2,"type":"set","id":"master.gain","value":-3}"#;
        ask(2, turn, 0.0);
        assert_eq!(studio_taken(), 8);
        assert_eq!(studio_taken(), 0, "said once");
        let after = look(6);
        assert!(
            after.contains(r#""id":"master.gain","value":-3.0"#),
            "{after}"
        );
        assert!(after.contains(r#""type":"live","values":[]"#), "{after}");
        assert_eq!(look(6), "");
        // The sound that is kept is the one that was set by hand.
        assert!(said(studio_flush(2)).contains(r#""master.gain": -3.0"#));
        studio_give_back();
        assert_eq!(studio_taken(), 4);
        assert!(look(6).contains("master.gain"));
    }

    #[test]
    fn a_track_that_goes_is_faded_even_where_a_lane_had_it_quiet() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        studio_strip(2, -60.0, 0.0, false, false);
        ask(
            2,
            r#"{"seq":1,"type":"note.on","note":60,"velocity":1}"#,
            0.0,
        );
        loudest(20);
        let quiet = loudest(20);
        studio_remove(2);
        assert!(quiet > 0.0 && loudest(FADE as usize) <= quiet * 1.5);
    }

    #[test]
    fn the_tempo_can_change_along_the_song() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        let tempos = [(0, 120.0), (960, 60.0)].map(|(at, bpm)| tern_song::Tempo { at, bpm });
        give(&tern_song::tempos_to_bytes(&tempos));
        studio_tempo();
        studio_play();
        // A second: half of it for the first beat, and half of the second.
        loudest(375);
        assert!((studio_beat() - 1.5).abs() < 1e-9);
    }

    /// Each track's ID and its peak on the left.
    fn levels() -> Vec<(Id, f32)> {
        let len = studio_levels();
        with(|page| {
            let (words, _) = page.output[..len].as_chunks::<4>();
            let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
            let (rows, _) = words.as_chunks::<3>();
            rows.iter().map(|r| (r[0], f32::from_bits(r[1]))).collect()
        })
    }

    /// The largest step from one sample to the next, which is large where there is a click.
    fn steepest(blocks: usize) -> f32 {
        let mut last = with(|page| page.left[BLOCK - 1]);
        let mut most = 0.0f32;
        for _ in 0..blocks {
            studio_render();
            for s in with(|page| page.left.to_vec()) {
                most = most.max((s - last).abs());
                last = s;
            }
        }
        most
    }

    #[test]
    fn tracks_come_and_go_while_it_plays() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        studio_play();
        let one = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],"tracks":[
            {"id":7,"instrument":{"kind":"tern","patch":"low"},"clips":[{"id":8,"at":0,
            "length":3840,"content":{"kind":"notes","loop":3840,"notes":[
            {"id":9,"at":0,"length":3840,"note":36,"velocity":1}]}}]}]},
            "patches":{"low":{"format":1}}}"#;
        give(one.as_bytes());
        assert_eq!(said(studio_add()), "");
        studio_seek(0);
        let usual = steepest(100);
        let now = levels();
        assert_eq!(now.iter().map(|l| l.0).collect::<Vec<_>>(), [1, 2, 7, 0]);
        assert!(now[0].1 == 0.0 && now[2].1 > 0.05, "{now:?}");
        assert_eq!(now[2].1, now[3].1);

        studio_strip(7, -20.0, 0.0, false, false);
        steepest(10);
        levels();
        steepest(50);
        assert!(levels()[2].1 < now[2].1 * 0.2);
        studio_strip(7, 0.0, 0.0, false, false);
        steepest(10);

        studio_remove(7);
        assert!(steepest(FADE as usize + 5) < usual * 1.2, "a click");
        assert_eq!(levels().len(), 3);
        assert_eq!(loudest(20), 0.0);
        assert_eq!(ask(7, r#"{"seq":1,"type":"describe"}"#, 0.0), "");

        // Back at once, as by undo, it is not taken away by the fade that was under way.
        give(one.as_bytes());
        studio_add();
        studio_remove(7);
        give(one.as_bytes());
        studio_add();
        steepest(FADE as usize + 5);
        assert_eq!(levels().len(), 4);
        studio_choose(7);
        assert!(ask(7, r#"{"seq":1,"type":"describe"}"#, 0.0).contains("described"));
    }

    #[test]
    fn each_track_has_its_own_sound_and_they_share_presets() {
        studio_start(48_000.0);
        give(b"Old{\"format\":1}");
        studio_keep(3);
        give(SONG.as_bytes());
        studio_open();
        assert!(ask(2, r#"{"seq":1,"type":"describe"}"#, 0.0).contains(r#""patch":"Mine""#));
        assert!(ask(1, r#"{"seq":1,"type":"preset.list"}"#, 0.0).contains("Old"));
        ask(
            1,
            r#"{"seq":2,"type":"set","id":"master.gain","value":-7}"#,
            1000.0,
        );
        let gain = r#"{"seq":3,"type":"get","id":"master.gain"}"#;
        assert!(ask(1, gain, 1000.0).contains("-7"));
        assert!(!ask(2, gain, 1000.0).contains("-7"));
        // Only what was edited is saved, and not at once.
        assert_eq!(studio_autosave(1, 1500.0), 0);
        assert_eq!(studio_autosave(2, 9000.0), 0);
        assert!(said(studio_autosave(1, 2100.0)).contains("-7"));
        assert_eq!(studio_flush(1), 0);

        ask(1, r#"{"seq":4,"type":"preset.save","name":"New"}"#, 3000.0);
        assert!(said(studio_saves()).contains("New"));
        assert!(ask(2, r#"{"seq":2,"type":"preset.list"}"#, 0.0).contains("New"));
        assert_eq!(ask(9, gain, 0.0), "", "there is no such track");
    }

    const DRUMS: &str = r#"{"song":{"format":3,"tempo":[{"at":0,"bpm":120}],"tracks":[
        {"id":5,"instrument":{"kind":"drums","pads":[
        {"note":36,"source":{"kind":"sample","sound":"snare"}},
        {"note":37,"source":{"kind":"tern","patch":"factory/Toy Organ","note":60}},
        {"note":38,"source":{"kind":"tern","patch":"factory/Toy Organ","note":48}}]}}]}}"#;

    #[test]
    fn keys_play_a_drum_track_and_its_pads_can_be_changed() {
        studio_start(48_000.0);
        give(DRUMS.as_bytes());
        assert_eq!(said(studio_open()), "");
        let on = r#"{"seq":1,"type":"note.on","note":36,"velocity":1}"#;
        assert_eq!(ask(5, on, 0.0), "");
        assert!(loudest(20) > 0.1);
        ask(5, r#"{"seq":2,"type":"note.off","note":36}"#, 0.0);
        loudest(400);
        let muted = DRUMS.replace(r#""note":36,"#, r#""note":36,"mute":true,"#);
        give(muted.as_bytes());
        assert_eq!(said(studio_instrument(5)), "");
        ask(5, on, 0.0);
        assert_eq!(loudest(20), 0.0);
    }

    #[test]
    fn a_kit_that_arrives_while_the_song_plays_gets_its_synths_one_at_a_time() {
        studio_start(48_000.0);
        give(SONG.as_bytes());
        studio_open();
        let pending = || with(|page| page.player.pending());
        // Stopped, there is no sound to interrupt.
        give(DRUMS.as_bytes());
        studio_add();
        assert_eq!(pending(), 0);
        studio_remove(5);
        studio_play();
        give(DRUMS.as_bytes());
        assert_eq!(said(studio_add()), "");
        assert_eq!(pending(), 2);
        assert_eq!(studio_build(), 0);
        assert_eq!(pending(), 1);
        studio_build();
        studio_build();
        assert_eq!(pending(), 0);
    }
}
