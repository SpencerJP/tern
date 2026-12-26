//! The studio for a web page's audio thread: every track's synth, each with the session its editor
//! talks to, and the player over them all. JavaScript writes into `studio_input`, calls one of
//! these, and reads any answer from `studio_output`.
//!
//! These run between blocks on the audio thread. Playing is always safe there. Opening a song or
//! loading a preset with new wavetables can click, as in the synth's own page.

use std::{cell::RefCell, sync::Arc, time::Duration};

use tern_protocol::{InstanceInfo, Request, ServerMessage};
use tern_session::{Connection, Kept, Session, edits, synth::Synth};
use tern_song::{File, Id, Played, Tempo, TempoMap};

use crate::{Player, load};

/// The browser's block.
const BLOCK: usize = 128;
/// How long after the last edit a sound is saved, so that it is not in the middle of a drag.
const QUIET: Duration = Duration::from_secs(1);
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
}

struct Page {
    rate: f32,
    player: Player,
    desks: Vec<Desk>,
    /// Saved presets, shared by every track.
    kept: Kept,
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
        let loaded = load(&file, self.rate);
        warnings.extend(loaded.warnings);
        self.player = loaded.player;
        let desks = loaded.synths.into_iter().map(|(track, synth)| {
            let presets = Box::new(self.kept.clone());
            let session = Session::new(info(track), Arc::clone(&synth) as _, Some(presets));
            let client = session.connect();
            Desk {
                track,
                synth,
                session,
                client,
                edited: None,
            }
        });
        self.desks = desks.collect();
        Ok(warnings)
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
        player: Player::new(rate, TempoMap::new(&[])),
        desks: Vec::new(),
        kept: Kept::default(),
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

/// Gives a track the notes in the input, as `song_played` says them.
#[unsafe(no_mangle)]
pub extern "C" fn studio_notes(track: Id) {
    with(|page| {
        let notes = Played::from_bytes(&page.input);
        drop(page.player.swap_notes(track, notes));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn studio_tempo(bpm: f64) {
    with(|page| {
        if bpm.is_finite() {
            let map = TempoMap::new(&[Tempo { at: 0, bpm }]);
            drop(page.player.swap_tempo(map));
        }
    });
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
        let Some(desk) = page.desks.iter_mut().find(|d| d.track == track) else {
            return 0;
        };
        let text = String::from_utf8_lossy(&page.input);
        let now = milliseconds(now_ms);
        let reply = desk.session.receive(&mut desk.client, &text, now);
        let edit = serde_json::from_str::<Request>(&text).is_ok_and(|r| edits(&r.command));
        if edit && !matches!(reply, ServerMessage::Error { .. }) {
            desk.edited = Some(now);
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
        let news = desk.session.changes(&mut desk.client);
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
    with(|page| page.player.render(&mut page.left, &mut page.right));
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

    const SONG: &str = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],
        "loop":{"start":0,"end":1920,"on":true},"tracks":[
        {"id":1,"instrument":{"kind":"tern","patch":"factory/Felt Keys"}},
        {"id":2,"instrument":{"kind":"tern","patch":"mine"}}]},
        "patches":{"mine":{"format":1,"name":"Mine"}}}"#;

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
}
