// What can be done to clips on the timeline, for the mouse, the keyboard and the buttons alike.

import { attempt, clamp, nearest } from "./actions";
import { instrumentOf } from "./feature";
import type { ClipInfo, NewClip, Place, SongInfo, Span } from "./generated/song";
import { mark, playhead, transport } from "./player";
import { choose, clipAt, notesOf, type SongState } from "./song";

/** Bars in a new clip, where there is room for them. */
const FRESH = 4;

export const barOf = (info: SongInfo) => (info.beats * 4 * 960) / info.unit;
export const endOf = (clip: ClipInfo) => clip.at + clip.length;

/** A clip and the row it is in. */
export type Picked = { clip: ClipInfo; row: number };

/** What was copied, with its rows and times counted from the first. */
let copied: { clips: NewClip[]; rows: number } = { clips: [], rows: 0 };

export type ClipActions = ReturnType<typeof clipActions>;

/** Everything here acts on the picked clips, and leaves picked what it made. `grid` is in ticks. */
export function clipActions(
  { info, track }: SongState,
  picked: ReadonlySet<number>,
  grid: number,
  setPicked: (ids: ReadonlySet<number>) => void,
) {
  const { tracks } = info;
  const all: Picked[] = [];
  tracks.forEach(({ clips }, row) => {
    for (const clip of clips) if (picked.has(clip.id)) all.push({ clip, row });
  });
  const mine = Math.max(0, tracks.findIndex((t) => t.id === track?.id));
  const start = Math.min(...all.map((p) => p.clip.at));
  const end = Math.max(...all.map((p) => endOf(p.clip)));

  /** Picks clips, and works on the first of them in the notes. */
  const pick = (ids: readonly number[]) => {
    setPicked(new Set(ids));
    const [first] = ids;
    if (first !== undefined) choose(null, first);
  };
  const put = (to: readonly Picked[], copy: boolean) => {
    const clips = to.map(({ clip, row }): Place => ({ clip: clip.id, track: tracks[row]!.id, at: clip.at }));
    if (!clips.length) return;
    const made = attempt({ type: copy ? "clips.copy" : "clips.move", clips });
    if (copy && made.length) pick(made);
  };
  const remove = () => {
    if (all.length) attempt({ type: "clips.remove", clips: all.map((p) => p.clip.id) });
    setPicked(new Set());
  };
  const copy = () => {
    const known = all.filter((p) => p.clip.loop > 0);
    if (!known.length) return;
    const top = Math.min(...known.map((p) => p.row));
    const first = Math.min(...known.map((p) => p.clip.at));
    const clips = known.map(({ clip: { id, at, length, loop, offset, swing }, row }) => {
      const notes = notesOf(id);
      const list = Array.from({ length: notes.count }, (_, i) => {
        const { id: _id, ...note } = notes.whole(i);
        return note;
      });
      return { track: row - top, at: at - first, length, loop, offset, swing, notes: list };
    });
    copied = { clips, rows: Math.max(...clips.map((c) => c.track)) + 1 };
  };
  /** The picked clips so much later and so many rows down, but none before the start or off the end. */
  const shifted = (ticks: number, rows: number): Picked[] => {
    const low = Math.min(...all.map((p) => p.row));
    const high = Math.max(...all.map((p) => p.row));
    const down = clamp(rows, -low, tracks.length - 1 - high);
    const by = Math.max(ticks, -start);
    return all.map(({ clip, row }) => ({ clip: { ...clip, at: clip.at + by }, row: row + down }));
  };
  return {
    all,
    /** The row of the track being worked on. */
    mine,
    put,
    pick,
    remove,
    copy,
    shifted,
    cut() {
      copy();
      remove();
    },
    trim(to: ClipInfo) {
      const span: Span = { clip: to.id, at: to.at, length: to.length };
      attempt({ type: "clips.trim", clips: [span] });
    },
    /** Where playing starts, on the chosen track and those under it. */
    paste() {
      const top = Math.max(0, Math.min(mine, tracks.length - copied.rows));
      const clips = copied.clips
        .filter((c) => c.track + top < tracks.length)
        .map((c) => ({ ...c, track: tracks[c.track + top]!.id, at: c.at + mark() }));
      if (clips.length) pick(attempt({ type: "clips.add", clips }));
    },
    /** Right after them. */
    duplicate: () => all.length && put(shifted(end - start, 0), true),
    /** At the playhead: the picked clips, or else the one of the chosen track. */
    split() {
      const at = transport.get() ? nearest(playhead(), grid) : mark();
      const here = track && clipAt(track, at);
      const clips = all.length ? all.map((p) => p.clip.id) : here ? [here.id] : [];
      const made = clips.length ? attempt({ type: "clips.split", clips, at }) : [];
      if (made.length) pick(made);
    },
    /** Has the song repeat them, or the whole of it if none are picked. */
    loop() {
      const ends = tracks.flatMap((t) => t.clips.map(endOf));
      const [from, to] = all.length ? [start, end] : [0, Math.max(0, ...ends)];
      if (to > from) attempt({ type: "loop", start: from, end: to, on: true });
    },
    /** A new clip from the start of the bar that a time is in, or from the end of the clip there. */
    add(row = mine, tick = mark()) {
      const to = tracks[row];
      if (!to || clipAt(to, tick)) return;
      const bar = barOf(info);
      const before = to.clips.filter((c) => endOf(c) <= tick).map(endOf);
      const at = Math.max(Math.floor(tick / bar) * bar, ...before);
      const next = Math.min(...to.clips.filter((c) => c.at > tick).map((c) => c.at));
      const length = Math.min(FRESH * bar, next - at);
      const loop = (instrumentOf(to)?.repeats ?? FRESH) * bar;
      const clip = { track: to.id, at, length, loop: Math.min(loop, Math.max(length, 30)), offset: 0, notes: [] };
      pick(attempt({ type: "clips.add", clips: [clip] }));
    },
    everything: () => pick(tracks.flatMap((t) => t.clips.map((c) => c.id))),
    /** The clip after the picked one in its track, or before it. */
    next(by: 1 | -1) {
      const clips = tracks[mine]?.clips ?? [];
      const from = clips.findIndex((c) => picked.has(c.id));
      const to = from < 0 ? 0 : clamp(from + by, 0, clips.length - 1);
      if (clips[to]) pick([clips[to].id]);
    },
  };
}

/** A time as a bar and a beat of it, both from 1. */
export function placeOf(info: SongInfo, tick: number) {
  const bar = barOf(info);
  return `${Math.floor(tick / bar) + 1}.${Math.floor(((tick % bar) * info.beats) / bar) + 1}`;
}

/** What is picked, in words. */
export function describeClips(info: SongInfo, all: readonly Picked[]) {
  if (all.length > 1) return `${all.length} clips chosen`;
  const [one] = all;
  if (!one) return "";
  const { clip, row } = one;
  const bar = barOf(info);
  const count = (ticks: number) => Math.round((ticks / bar) * 100) / 100;
  const bars = (ticks: number) => `${count(ticks)} bar${count(ticks) === 1 ? "" : "s"}`;
  const loop = clip.loop > 0 && clip.loop < clip.length ? `, repeating ${bars(clip.loop)}` : "";
  return `Clip of ${info.tracks[row]?.title ?? "the track"} at ${placeOf(info, clip.at)}, ${bars(clip.length)} long${loop}`;
}
