// Generated from crates/song by `cargo xtask gen`. Do not edit.

export type NewNote = { at: number, length: number, note: number, velocity: number, };

export type Note = { id: number, 
/**
 * From the pattern's start.
 */
at: number, length: number, 
/**
 * As in MIDI: 60 is middle C.
 */
note: number, 
/**
 * Above 0, up to 1.
 */
velocity: number, };

export type Settings = { name: string, gain_db: number, pan: number, mute: boolean, solo: boolean, };

export type NewClip = { track: number, at: number, length: number, 
/**
 * How much of its notes repeats.
 */
loop: number, 
/**
 * Where in that it begins.
 */
offset: number, notes: Array<NewNote>, };

export type Place = { clip: number, track: number, at: number, };

export type Span = { clip: number, at: number, length: number, };

export type Edit = { "type": "notes.add", clip: number, notes: Array<NewNote>, } | { "type": "notes.change", clip: number, notes: Array<Note>, } | { "type": "notes.remove", clip: number, ids: Array<number>, } | { "type": "clips.add", clips: Array<NewClip>, } | { "type": "clips.copy", clips: Array<Place>, } | { "type": "clips.move", clips: Array<Place>, } | { "type": "clips.trim", clips: Array<Span>, } | { "type": "clips.split", clips: Array<number>, at: number, } | { "type": "clips.remove", clips: Array<number>, } | { "type": "clip.loop", clip: number, loop: number, fill: boolean, } | { "type": "tempo", bpm: number, } | { "type": "loop", start: number, end: number, on: boolean, } | { "type": "track.add", after: number | null, } | { "type": "track.remove", track: number, } | { "type": "track.move", track: number, to: number, } | { "type": "track.set", track: number, settings: Settings, } | { "type": "track.patch", track: number, patch: string, };

export type LoopInfo = { start: number, end: number, on: boolean, };

export type ClipInfo = { id: number, at: number, length: number, 
/**
 * The length of the notes that repeat in it, or 0 if it has none that this version can read.
 */
loop: number, 
/**
 * Where in that the clip begins.
 */
offset: number, };

export type TrackInfo = { id: number, name: string, 
/**
 * The key of its patch, if its instrument is one this version has.
 */
patch: string | null, gain_db: number, pan: number, mute: boolean, solo: boolean, clips: Array<ClipInfo>, };

export type SongInfo = { bpm: number, 
/**
 * Beats in a bar, and which note is one.
 */
beats: number, unit: number, loop: LoopInfo | null, tracks: Array<TrackInfo>, undo: boolean, redo: boolean, };

export type SongReply = { 
/**
 * Why nothing was done.
 */
error: string | null, 
/**
 * The notes or clips an edit made, or the track.
 */
ids: Array<number>, 
/**
 * The tracks that are new or whose notes have changed, and have to be sent to the player again.
 */
tracks: Array<number>, 
/**
 * What will not be as it was in a file just opened.
 */
warnings: Array<string>, song: SongInfo | null, };
