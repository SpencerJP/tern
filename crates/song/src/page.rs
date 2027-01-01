//! The song for a web page, off the audio thread. JavaScript writes into `song_input`, calls one of
//! these, and reads what it has to say from `song_output`. Each returns the length of that.
//!
//! Notes go out as plain numbers and not JSON, because a song can have thousands of them and they
//! are read after every edit.

use std::{cell::RefCell, collections::BTreeMap};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    Content, Done, Edit, Editor, Effect, File, Id, Instrument, Pad, PadSource, Point, Song, Target,
    Tempo, Variant, compile,
    document::{Cycle, Note, STRAIGHT},
    from_midi, lanes_to_bytes, tempos_to_bytes, to_midi,
};

/// Longest input: a song file.
const LONGEST: usize = 1 << 26;

#[derive(Default)]
struct Page {
    editor: Option<Editor>,
    /// The variations for the song that is opened next.
    beside: BTreeMap<Id, Vec<Variant>>,
    input: Vec<u8>,
    output: Vec<u8>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
}

/// The answer to an edit, an undo or a question.
#[derive(Debug, Serialize, TS)]
pub struct SongReply {
    /// Why nothing was done.
    error: Option<String>,
    /// The notes or clips an edit made, or the track or the lane.
    ids: Vec<Id>,
    /// The tracks that are new or whose notes have changed, and have to be sent to the player again.
    tracks: Vec<Id>,
    /// The tracks whose automation has changed.
    lanes: Vec<Id>,
    /// What will not be as it was in a file just opened.
    warnings: Vec<String>,
    /// The tracks that have turned to another variation of their sound.
    sounds: Vec<Id>,
    song: Option<SongInfo>,
}

/// A song without its notes.
#[derive(Debug, Serialize, TS)]
pub struct SongInfo {
    /// By time, the first at 0.
    tempo: Vec<Tempo>,
    /// Beats in a bar, and which note is one.
    beats: u32,
    unit: u32,
    #[serde(rename = "loop")]
    cycle: Option<LoopInfo>,
    tracks: Vec<TrackInfo>,
    /// The numbers of the steps that `undo` and `redo` would do next, or 0 for none. Later steps
    /// have a higher one.
    undo: u32,
    redo: u32,
}

#[derive(Debug, Serialize, TS)]
pub struct LoopInfo {
    start: u32,
    end: u32,
    on: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct TrackInfo {
    id: Id,
    /// What to call it, which is never empty.
    title: String,
    /// The name that someone gave it, if any.
    name: String,
    /// The key of its patch, if its instrument is one this version has.
    patch: Option<String>,
    /// Its pads, if it is a drum track.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pads: Option<Vec<Pad>>,
    /// What that patch is called, as far as the song knows.
    preset: String,
    /// The variations of its sound, if it has any. The one with its `patch` is in use.
    variants: Vec<Variant>,
    gain_db: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    frozen: bool,
    clips: Vec<ClipInfo>,
    lanes: Vec<LaneInfo>,
    /// What its sound goes through, in this order.
    effects: Vec<Effect>,
}

/// Automation that this version can do.
#[derive(Debug, Serialize, TS)]
pub struct LaneInfo {
    id: Id,
    target: Target,
    points: Vec<Point>,
}

#[derive(Debug, Serialize, TS)]
pub struct ClipInfo {
    id: Id,
    at: u32,
    length: u32,
    /// The length of the notes that repeat in it, or 0 if it has none that this version can read.
    #[serde(rename = "loop")]
    cycle: u32,
    /// Where in that the clip begins.
    offset: u32,
    /// As a percentage, from 50, which is none.
    swing: u8,
}

/// The types above for the page, written by `cargo xtask gen`.
pub fn typescript() -> String {
    let config = ts_rs::Config::default();
    let types = [
        crate::NewNote::decl(&config),
        Note::decl(&config),
        Pad::decl(&config),
        PadSource::decl(&config),
        crate::Settings::decl(&config),
        crate::NewClip::decl(&config),
        crate::Place::decl(&config),
        crate::Span::decl(&config),
        Tempo::decl(&config),
        Target::decl(&config),
        Point::decl(&config),
        Effect::decl(&config),
        Variant::decl(&config),
        Edit::decl(&config),
        LaneInfo::decl(&config),
        LoopInfo::decl(&config),
        ClipInfo::decl(&config),
        TrackInfo::decl(&config),
        SongInfo::decl(&config),
        SongReply::decl(&config),
    ];
    let mut out = "// Generated from crates/song by `cargo xtask gen`. Do not edit.\n".to_owned();
    for declaration in types {
        out += &format!("\nexport {declaration}\n");
    }
    out
}

fn info(editor: &Editor) -> SongInfo {
    let song = editor.song();
    let meter = song.meter.first();
    let titled = song.tracks.iter().zip(song.titles());
    let tracks = titled.map(|(track, title)| TrackInfo {
        id: track.id,
        title,
        name: track.name.clone(),
        patch: match &track.instrument {
            Instrument::Tern { patch, .. } => Some(patch.clone()),
            Instrument::Drums { .. } | Instrument::Unknown(_) => None,
        },
        pads: match &track.instrument {
            Instrument::Drums { pads } => Some(pads.clone()),
            _ => None,
        },
        preset: match &track.instrument {
            Instrument::Tern { preset, .. } => preset.clone(),
            Instrument::Drums { .. } | Instrument::Unknown(_) => String::new(),
        },
        variants: editor.variants(track.id),
        gain_db: track.gain_db,
        pan: track.pan,
        mute: track.mute,
        solo: track.solo,
        frozen: track.frozen,
        clips: track
            .clips
            .iter()
            .map(|clip| {
                let (cycle, offset, swing) = match &clip.content {
                    Content::Notes(pattern) => (pattern.cycle, pattern.offset, pattern.swing),
                    Content::Unknown(_) => (0, 0, STRAIGHT),
                };
                ClipInfo {
                    id: clip.id,
                    at: clip.at,
                    length: clip.length,
                    cycle,
                    offset,
                    swing,
                }
            })
            .collect(),
        lanes: track
            .lanes
            .iter()
            .filter(|lane| !matches!(lane.target, Target::Unknown(_)))
            .map(|lane| LaneInfo {
                id: lane.id,
                target: lane.target.clone(),
                points: lane.points.clone(),
            })
            .collect(),
        effects: track.effects.clone(),
    });
    SongInfo {
        tempo: song.tempo.clone(),
        beats: meter.map_or(4, |m| m.beats),
        unit: meter.map_or(4, |m| m.unit),
        cycle: song
            .cycle
            .map(|Cycle { start, end, on }| LoopInfo { start, end, on }),
        tracks: tracks.collect(),
        undo: editor.next().0,
        redo: editor.next().1,
    }
}

impl Page {
    fn say(&mut self, bytes: Vec<u8>) -> usize {
        self.output = bytes;
        self.output.len()
    }

    fn reply(&mut self, done: Result<Done, String>) -> usize {
        self.reply_with(done, Vec::new())
    }

    /// Opens a song, or says why not and leaves the one there was.
    fn open(&mut self, read: Result<(Song, Vec<String>), String>) -> usize {
        let beside = std::mem::take(&mut self.beside);
        match read {
            Ok((song, warnings)) => {
                let mut editor = Editor::new(song);
                editor.recall(beside);
                self.editor = Some(editor);
                self.reply_with(Ok(Done::default()), warnings)
            }
            Err(error) => self.reply(Err(error)),
        }
    }

    fn reply_with(&mut self, done: Result<Done, String>, warnings: Vec<String>) -> usize {
        let (done, error) = match done {
            Ok(done) => (done, None),
            Err(error) => (Done::default(), Some(error)),
        };
        let reply = SongReply {
            error,
            ids: done.ids,
            tracks: done.tracks,
            lanes: done.lanes,
            warnings,
            sounds: done.sounds,
            song: self.editor.as_ref().map(info),
        };
        self.say(serde_json::to_vec(&reply).unwrap_or_default())
    }

    fn act(&mut self, act: impl FnOnce(&mut Editor) -> Result<Done, String>) -> usize {
        let done = match &mut self.editor {
            Some(editor) => act(editor),
            None => Err("there is no song".into()),
        };
        self.reply(done)
    }
}

fn with<T>(act: impl FnOnce(&mut Page) -> T) -> T {
    PAGE.with_borrow_mut(act)
}

/// Makes room for `len` bytes and says where to write them.
#[unsafe(no_mangle)]
pub extern "C" fn song_input(len: usize) -> *mut u8 {
    with(|page| {
        page.input.clear();
        page.input.resize(len.min(LONGEST), 0);
        page.input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn song_output() -> *const u8 {
    with(|page| page.output.as_ptr())
}

/// Starts a new song. Says a `SongReply`.
#[unsafe(no_mangle)]
pub extern "C" fn song_new() -> usize {
    with(|page| {
        page.editor = Some(Editor::new(Song::start()));
        page.reply(Ok(Done::default()))
    })
}

/// Opens the song file in the input. If it cannot be read, the song that was open stays. Says a
/// `SongReply`.
#[unsafe(no_mangle)]
pub extern "C" fn song_open() -> usize {
    with(|page| {
        let read = File::parse(&String::from_utf8_lossy(&page.input));
        page.open(read.map(|(file, warnings)| (file.song, warnings)))
    })
}

/// Takes the variations in the input, as `song_variants` says them, for the song that is opened next.
#[unsafe(no_mangle)]
pub extern "C" fn song_beside() {
    with(|page| page.beside = serde_json::from_slice(&page.input).unwrap_or_default());
}

/// Says what is to be kept beside the song, as its file does not have that: the variations of each
/// track's sound. Nothing if there are none.
#[unsafe(no_mangle)]
pub extern "C" fn song_variants() -> usize {
    with(|page| {
        let all = page.editor.as_ref().map(Editor::all_variants);
        let some = all.filter(|all| !all.is_empty());
        let said = some.and_then(|all| serde_json::to_vec(&all).ok());
        page.say(said.unwrap_or_default())
    })
}

/// As `song_open`, for the MIDI file in the input.
#[unsafe(no_mangle)]
pub extern "C" fn song_open_midi() -> usize {
    with(|page| page.open(from_midi(&page.input)))
}

/// Says the song as a MIDI file.
#[unsafe(no_mangle)]
pub extern "C" fn song_midi() -> usize {
    with(|page| {
        let midi = page.editor.as_ref().map(|e| to_midi(e.song()));
        page.say(midi.unwrap_or_default())
    })
}

/// An edit as the page sends it.
#[derive(Deserialize)]
struct Sent {
    /// Undone together with the edit before it.
    #[serde(default)]
    join: bool,
    #[serde(flatten)]
    edit: Edit,
}

/// Does the `Edit` in the input, which can also say `"join": true`. Says a `SongReply`.
#[unsafe(no_mangle)]
pub extern "C" fn song_edit() -> usize {
    with(|page| {
        let sent = serde_json::from_slice(&page.input);
        page.act(|editor| {
            let Sent { join, edit } = sent.map_err(|e| e.to_string())?;
            if join {
                editor.join(edit)
            } else {
                editor.edit(edit)
            }
        })
    })
}

/// Says a `SongReply`, as does `song_redo`.
#[unsafe(no_mangle)]
pub extern "C" fn song_undo() -> usize {
    with(|page| page.act(|editor| Ok(editor.undo())))
}

#[unsafe(no_mangle)]
pub extern "C" fn song_redo() -> usize {
    with(|page| page.act(|editor| Ok(editor.redo())))
}

/// A `File` without patches. This one borrows, as a long song is saved after every pause.
#[derive(Serialize)]
struct Bare<'a> {
    song: &'a Song,
}

/// Says the song as a file, without its patches.
#[unsafe(no_mangle)]
pub extern "C" fn song_file() -> usize {
    with(|page| {
        let song = page.editor.as_ref().map(Editor::song);
        let file = song.and_then(|song| serde_json::to_vec(&Bare { song }).ok());
        page.say(file.unwrap_or_default())
    })
}

/// Says a song file with one of the tracks alone, for `studio_add`.
#[unsafe(no_mangle)]
pub extern "C" fn song_track(track: Id) -> usize {
    with(|page| {
        let song = page.editor.as_ref().map(Editor::song);
        let alone = song.and_then(|song| {
            let track = song.tracks.iter().find(|t| t.id == track)?;
            let song = Song {
                format: song.format,
                next_id: song.next_id,
                tempo: song.tempo.clone(),
                meter: song.meter.clone(),
                cycle: song.cycle,
                tracks: vec![track.clone()],
                effects: Vec::new(),
            };
            let patches = Default::default();
            Some(File { song, patches }.to_json().into_bytes())
        });
        page.say(alone.unwrap_or_default())
    })
}

/// Says a clip's notes by time, each as seven 32-bit numbers: ID, start, length, note, velocity as
/// a float, pitch, and chance as a float. None is past the clip's loop, or across the end of it.
#[unsafe(no_mangle)]
pub extern "C" fn song_notes(clip: Id) -> usize {
    with(|page| {
        let clip = page.editor.as_ref().and_then(|e| e.clip(clip));
        let mut out = Vec::new();
        if let Some(Content::Notes(pattern)) = clip.map(|c| &c.content) {
            for n in pattern.notes.iter().take_while(|n| n.at < pattern.cycle) {
                let length = n.length.min(pattern.cycle - n.at);
                let words = [
                    n.id,
                    n.at,
                    length,
                    n.note.into(),
                    n.velocity.to_bits(),
                    i32::from(n.pitch).cast_unsigned(),
                    n.chance.to_bits(),
                ];
                for word in words {
                    out.extend_from_slice(&word.to_le_bytes());
                }
            }
        }
        page.say(out)
    })
}

/// Says what a track plays, for `studio_notes`.
#[unsafe(no_mangle)]
pub extern "C" fn song_played(track: Id) -> usize {
    with(|page| {
        let mut tracks = page.editor.iter().flat_map(|e| &e.song().tracks);
        let track = tracks.find(|t| t.id == track);
        let played = track.map(compile).unwrap_or_default();
        page.say(played.iter().flat_map(|n| n.to_bytes()).collect())
    })
}

/// Says a track's automation, for `studio_lanes`.
#[unsafe(no_mangle)]
pub extern "C" fn song_lanes(track: Id) -> usize {
    with(|page| {
        let mut tracks = page.editor.iter().flat_map(|e| &e.song().tracks);
        let track = tracks.find(|t| t.id == track);
        page.say(track.map(|t| lanes_to_bytes(&t.lanes)).unwrap_or_default())
    })
}

/// Says the song's tempos, for `studio_tempo`.
#[unsafe(no_mangle)]
pub extern "C" fn song_tempo() -> usize {
    with(|page| {
        let tempo = page.editor.as_ref().map(|e| &e.song().tempo);
        page.say(tempo.map(|t| tempos_to_bytes(t)).unwrap_or_default())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Played;

    fn give(text: &str) {
        song_input(text.len());
        with(|page| page.input.copy_from_slice(text.as_bytes()));
    }

    fn said(len: usize) -> String {
        with(|page| String::from_utf8_lossy(&page.output[..len]).into_owned())
    }

    #[test]
    fn a_page_edits_undoes_and_reopens_a_song() {
        assert!(said(song_undo()).contains("there is no song"));
        song_new();
        give(
            r#"{"type":"notes.add","clip":2,"notes":[{"at":480,"length":240,"note":60,"velocity":0.5}]}"#,
        );
        let reply = said(song_edit());
        assert!(reply.contains(r#""ids":[3],"tracks":[1]"#), "{reply}");
        assert!(reply.contains(r#""undo":1"#), "{reply}");

        assert_eq!(song_notes(2), 28);
        let len = song_played(1);
        let played = with(|page| Played::from_bytes(&page.output[..len]));
        assert_eq!((played.len(), played[0].at, played[0].end), (1, 480, 720));

        let file = said(song_file());
        assert!(said(song_undo()).contains(r#""tracks":[1]"#));
        assert_eq!(song_notes(2), 0);
        give(&file);
        assert!(said(song_open()).contains(r#""error":null"#));
        assert_eq!(song_notes(2), 28);
        give(
            r#"{"type":"lane.add","track":1,"target":{"kind":"param","param":"a.b"},
                "points":[{"at":5,"value":0.5}]}"#,
        );
        let reply = said(song_edit());
        assert!(reply.contains(r#""tracks":[],"lanes":[1]"#), "{reply}");
        let len = song_lanes(1);
        let lanes = with(|page| crate::lanes_from_bytes(&page.output[..len]));
        assert_eq!(
            (lanes.len(), lanes[0].points[0].at, song_tempo()),
            (1, 5, 12)
        );
        song_undo();
        give(r#"{"type":"track.add","after":null}"#);
        let reply = said(song_edit());
        assert!(reply.contains(r#""ids":[5],"tracks":[5]"#), "{reply}");
        assert!(
            reply.contains(r#""title":"Rubber Band 2","name":"""#),
            "{reply}"
        );
        let (alone, _) = File::parse(&said(song_track(5))).unwrap();
        assert_eq!(alone.song.tracks[0].title(), "Rubber Band");
        assert_eq!((alone.song.tracks.len(), song_track(9)), (1, 0));
        let len = song_midi();
        let midi = with(|page| page.output[..len].to_vec());
        song_input(midi.len());
        with(|page| page.input.copy_from_slice(&midi));
        assert!(
            said(song_open_midi())
                .contains(r#""error":null,"ids":[],"tracks":[],"lanes":[],"warnings":[]"#)
        );
        assert_eq!(song_notes(2), 28);
        give("nonsense");
        assert!(said(song_open_midi()).contains("not a MIDI file"));
        assert!(said(song_open()).contains("not a song file"));
        assert_eq!(song_notes(2), 28, "what was open stays");
    }

    #[test]
    fn generated_types_are_current() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ui/src/studio/generated/song.ts"
        );
        let now = typescript();
        if std::env::var_os("TERN_WRITE_TYPES").is_some() {
            std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
            std::fs::write(file, &now).unwrap();
        }
        let saved = std::fs::read_to_string(file).unwrap_or_default();
        assert!(
            saved.replace('\r', "") == now,
            "stale: run `cargo xtask gen`"
        );
    }
}
