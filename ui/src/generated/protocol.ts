// Generated from crates/protocol by `cargo xtask gen`. Do not edit.

export type ParamInfo = { id: string, name: string, min: number, max: number, default: number, unit: string, value: number, 
/**
 * Names of the values 0, 1, 2, ... Empty for numbers.
 */
choices: Array<string>, 
/**
 * Knob travel is `((value - min) / (max - min)) ^ skew`.
 */
skew: number, 
/**
 * The smallest change, or 0 for any.
 */
step: number, 
/**
 * Whether the modulation matrix can move it.
 */
modulatable: boolean, };

export type InstanceInfo = { id: string, product: string, version: string, branch: string, commit: string, worktree: string, };

export type LiveValue = { id: string, value: number, };

export type PlayheadInfo = { 
/**
 * The modulation source, such as "env1".
 */
source: string, 
/**
 * The voice's number, which stays the same for as long as its note sounds.
 */
voice: number, 
/**
 * Which part of the shape, from 0. An envelope's are delay, attack, hold, decay, sustain
 * and release; an LFO has only one.
 */
stage: number, 
/**
 * How far through that part, 0 to 1.
 */
progress: number, 
/**
 * What it is putting out, 0 to 1.
 */
level: number, };

export type TableEdit = { "op": "draw", frame: number, points: Array<number>, } | { "op": "harmonics", frame: number, levels: Array<number>, } | { "op": "copy", frame: number, } | { "op": "remove", frame: number, } | { "op": "morph", count: number, };

export type RouteInfo = { src: string, dst: string, 
/**
 * -1 to 1 of the knob's travel.
 */
amount: number, bipolar: boolean, 
/**
 * Another source that scales this route.
 */
via: string | null, };

export type LfoInfo = { lfo: string, points: Array<[number, number, number]>, };

export type Command = { "type": "describe" } | { "type": "get", id: string, } | { "type": "set", id: string, value: number, } | { "type": "gesture.begin", id: string, } | { "type": "gesture.end", id: string, } | { "type": "patch.rename", name: string, } | { "type": "note.on", note: number, velocity: number, } | { "type": "note.off", note: number, } | { "type": "note.bend", value: number, } | { "type": "note.wheel", value: number, } | { "type": "note.pressure", value: number, } | { "type": "wavetable.load", osc: string, name: string, data: string | null, } | { "type": "mod.set", routes: Array<RouteInfo>, } | { "type": "lfo.set", lfo: string, points: Array<[number, number, number]> | null, } | { "type": "fx.order", order: Array<string>, } | { "type": "undo" } | { "type": "redo" } | { "type": "preset.list" } | { "type": "preset.load", name: string, } | { "type": "preset.save", name: string, 
/**
 * Left out, the preset keeps the tags it has.
 */
tags: Array<string> | null, } | { "type": "preset.delete", name: string, } | { "type": "wavetable.edit", osc: string, edit: TableEdit, } | { "type": "wavetable.frame", osc: string, frame: number, } | { "type": "wavetable.view", osc: string, } | { "type": "filter.view", filter: string, };

export type Request = { seq: number, } & ({ "type": "describe" } | { "type": "get", id: string, } | { "type": "set", id: string, value: number, } | { "type": "gesture.begin", id: string, } | { "type": "gesture.end", id: string, } | { "type": "patch.rename", name: string, } | { "type": "note.on", note: number, velocity: number, } | { "type": "note.off", note: number, } | { "type": "note.bend", value: number, } | { "type": "note.wheel", value: number, } | { "type": "note.pressure", value: number, } | { "type": "wavetable.load", osc: string, name: string, data: string | null, } | { "type": "mod.set", routes: Array<RouteInfo>, } | { "type": "lfo.set", lfo: string, points: Array<[number, number, number]> | null, } | { "type": "fx.order", order: Array<string>, } | { "type": "undo" } | { "type": "redo" } | { "type": "preset.list" } | { "type": "preset.load", name: string, } | { "type": "preset.save", name: string, 
/**
 * Left out, the preset keeps the tags it has.
 */
tags: Array<string> | null, } | { "type": "preset.delete", name: string, } | { "type": "wavetable.edit", osc: string, edit: TableEdit, } | { "type": "wavetable.frame", osc: string, frame: number, } | { "type": "wavetable.view", osc: string, } | { "type": "filter.view", filter: string, });

export type ServerMessage = { "type": "described", seq: number, instance: InstanceInfo, params: Array<ParamInfo>, patch: string, routes: Array<RouteInfo>, lfos: Array<LfoInfo>, 
/**
 * Every effect's name, in the order they run.
 */
fx_order: Array<string>, 
/**
 * Every modulation source's name.
 */
sources: Array<string>, } | { "type": "modulation", routes: Array<RouteInfo>, lfos: Array<LfoInfo>, fx_order: Array<string>, } | { "type": "history", undo: boolean, redo: boolean, } | { "type": "presets", seq: number, names: Array<string>, 
/**
 * By preset name, for those with any.
 */
tags: { [key in string]: Array<string> }, 
/**
 * The names that cannot be deleted.
 */
built_in: Array<string>, } | { "type": "table", seq: number, osc: string, frames: Array<Array<number>>, } | { "type": "response", seq: number, filter: string, db: Array<number>, } | { "type": "live", values: Array<LiveValue>, } | { "type": "playheads", heads: Array<PlayheadInfo>, } | { "type": "frame", seq: number, osc: string, 
/**
 * Which one this is, from 0, and how many there are.
 */
frame: number, count: number, samples: Array<number>, 
/**
 * The first harmonics, the loudest being 1.
 */
harmonics: Array<number>, } | { "type": "value", seq: number, id: string, value: number, } | { "type": "ok", seq: number, note: string | null, } | { "type": "error", seq: number, message: string, } | { "type": "changed", id: string, value: number, } | { "type": "patch", name: string, };
