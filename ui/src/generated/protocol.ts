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
step: number, };

export type InstanceInfo = { id: string, product: string, version: string, branch: string, commit: string, worktree: string, };

export type Command = { "type": "describe" } | { "type": "get", id: string, } | { "type": "set", id: string, value: number, } | { "type": "gesture.begin", id: string, } | { "type": "gesture.end", id: string, } | { "type": "patch.rename", name: string, } | { "type": "note.on", note: number, velocity: number, } | { "type": "note.off", note: number, } | { "type": "wavetable.load", osc: string, name: string, data: string | null, };

export type Request = { seq: number, } & ({ "type": "describe" } | { "type": "get", id: string, } | { "type": "set", id: string, value: number, } | { "type": "gesture.begin", id: string, } | { "type": "gesture.end", id: string, } | { "type": "patch.rename", name: string, } | { "type": "note.on", note: number, velocity: number, } | { "type": "note.off", note: number, } | { "type": "wavetable.load", osc: string, name: string, data: string | null, });

export type ServerMessage = { "type": "described", seq: number, instance: InstanceInfo, params: Array<ParamInfo>, patch: string, } | { "type": "value", seq: number, id: string, value: number, } | { "type": "ok", seq: number, note: string | null, } | { "type": "error", seq: number, message: string, } | { "type": "changed", id: string, value: number, } | { "type": "patch", name: string, };
