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

export type Settings = { 
/**
 * Empty to go by its preset's.
 */
name: string, gain_db: number, pan: number, mute: boolean, solo: boolean, frozen: boolean, };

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

export type Tempo = { at: number, 
/**
 * Quarter notes a minute.
 */
bpm: number, };

export type Target = { "kind": "volume" } | { "kind": "pan" } | { "kind": "param", param: string, };

export type Point = { at: number, 
/**
 * How far along the knob's travel, 0 to 1. Lines between points are straight there, as in
 * Live, so a sweep of a filter sounds even.
 */
value: number, };

export type Variant = { name: string, 
/**
 * The key of its patch.
 */
patch: string, 
/**
 * What that is called.
 */
preset: string, };

export type Edit = { "type": "notes.add", clip: number, notes: Array<NewNote>, } | { "type": "notes.change", clip: number, notes: Array<Note>, } | { "type": "notes.remove", clip: number, ids: Array<number>, } | { "type": "clips.add", clips: Array<NewClip>, } | { "type": "clips.copy", clips: Array<Place>, } | { "type": "clips.move", clips: Array<Place>, } | { "type": "clips.trim", clips: Array<Span>, } | { "type": "clips.split", clips: Array<number>, at: number, } | { "type": "clips.remove", clips: Array<number>, } | { "type": "clip.loop", clip: number, loop: number, fill: boolean, } | { "type": "tempo.set", at: number, bpm: number, } | { "type": "tempo.move", from: number, to: number, } | { "type": "tempo.remove", at: number, } | { "type": "loop", start: number, end: number, on: boolean, } | { "type": "track.add", after: number | null, } | { "type": "track.remove", track: number, } | { "type": "track.move", track: number, to: number, } | { "type": "lane.add", track: number, target: Target, points: Array<Point>, } | { "type": "lane.remove", lane: number, } | { "type": "lane.draw", lane: number, start: number, end: number, points: Array<Point>, } | { "type": "track.set", track: number, settings: Settings, } | { "type": "track.patch", track: number, patch: string, } | { "type": "track.preset", track: number, name: string, } | { "type": "track.variants", track: number, patch: string, variants: Array<Variant>, };

export type LaneInfo = { id: number, target: Target, points: Array<Point>, };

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

export type TrackInfo = { id: number, 
/**
 * What to call it, which is never empty.
 */
title: string, 
/**
 * The name that someone gave it, if any.
 */
name: string, 
/**
 * The key of its patch, if its instrument is one this version has.
 */
patch: string | null, 
/**
 * What that patch is called, as far as the song knows.
 */
preset: string, 
/**
 * The variations of its sound, if it has any. The one with its `patch` is in use.
 */
variants: Array<Variant>, gain_db: number, pan: number, mute: boolean, solo: boolean, frozen: boolean, clips: Array<ClipInfo>, lanes: Array<LaneInfo>, };

export type SongInfo = { 
/**
 * By time, the first at 0.
 */
tempo: Array<Tempo>, 
/**
 * Beats in a bar, and which note is one.
 */
beats: number, unit: number, loop: LoopInfo | null, tracks: Array<TrackInfo>, undo: boolean, redo: boolean, 
/**
 * Whether what `undo` and `redo` would do is to change a track's variations.
 */
undo_turns: boolean, redo_turns: boolean, };

export type SongReply = { 
/**
 * Why nothing was done.
 */
error: string | null, 
/**
 * The notes or clips an edit made, or the track or the lane.
 */
ids: Array<number>, 
/**
 * The tracks that are new or whose notes have changed, and have to be sent to the player again.
 */
tracks: Array<number>, 
/**
 * The tracks whose automation has changed.
 */
lanes: Array<number>, 
/**
 * What will not be as it was in a file just opened.
 */
warnings: Array<string>, 
/**
 * The tracks that have turned to another variation of their sound.
 */
sounds: Array<number>, song: SongInfo | null, };
