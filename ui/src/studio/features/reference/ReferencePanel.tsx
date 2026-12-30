// A recording to hold a track's sound against: its wave, the part that counts, and how near the track is.

import { type PointerEvent, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "../../../Icon";
import { compare } from "./comparing";
import { Field, Press } from "../../controls";
import { begin, readColours } from "../../draw";
import { followReference, hearing, playReference, stopReference } from "./hearing";
import { matching, trimOf } from "../../matching";
import { flush, wholeTrack } from "../../player";
import {
  addReference,
  BLOCK,
  chooseReference,
  type Heard,
  hear,
  LONGEST_PART,
  openReferences,
  prefs,
  type Reference,
  references,
  removeReference,
  setPart,
} from "./references";
import { SECONDS, seek } from "./seeking";
import { song } from "../../song";
import { saying } from "../../songs";

const FILES = "audio/*,.wav,.mp3,.flac,.ogg,.m4a,.aiff";
/** How near an edge of the part a finger or the mouse has to be to take it, in pixels. */
const REACH = 14;
/** The shortest part that can be dragged, in seconds. */
const SHORTEST = 0.05;

type Part = { start: number; length: number };
type Said = { wrong: boolean; text: string };

/** The input that hands a file over, which is there even while the panel is not. Programs fill it by its
 * ID, as the guide says. */
export function ReferenceFile() {
  return (
    <input
      type="file"
      id="reference-file"
      aria-label="A recording to use as a reference"
      hidden
      accept={FILES}
      onChange={(e) => {
        const file = e.target.files?.[0];
        // So that the same one can be chosen again.
        if (file) void take(file).finally(() => (e.target.value = ""));
      }}
    />
  );
}

/** What went wrong with the last file, for the panel. */
let refused = "";
const heedful = new Set<() => void>();
const refusals = {
  subscribe(listener: () => void) {
    heedful.add(listener);
    return () => void heedful.delete(listener);
  },
  get: () => refused,
};
function refuse(why: string) {
  refused = why;
  for (const listener of heedful) listener();
}

async function take(file: File) {
  prefs.set({ reference: true });
  refuse("");
  await addReference(file, file.name).catch((error: unknown) => refuse(saying(error)));
}

const pick = () => document.querySelector<HTMLInputElement>("#reference-file")?.click();

export function ReferencePanel() {
  const { all, chosen } = useSyncExternalStore(references.subscribe, references.get);
  const wrong = useSyncExternalStore(refusals.subscribe, refusals.get);
  const [over, setOver] = useState(false);
  const reference = all.find((r) => r.id === chosen);
  useEffect(() => {
    openReferences().catch((error: unknown) => refuse(saying(error)));
  }, []);
  return (
    <section
      className={over ? "reference over" : "reference"}
      aria-label="Reference"
      onDragOver={(e) => {
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        const file = e.dataTransfer.files[0];
        if (file) void take(file);
      }}
    >
      {reference ? (
        <Chosen key={reference.id} reference={reference} all={all} />
      ) : (
        <div className="tools">
          <button type="button" onClick={pick}>
            <Icon name="add" />
            Choose a recording
          </button>
          <p>Drop a recording of one sound here to compare a track with it. It stays in this browser.</p>
        </div>
      )}
      {wrong && (
        <p className="says wrong" role="alert">
          {wrong}
        </p>
      )}
    </section>
  );
}

function Chosen({ reference, all }: { reference: Reference; all: readonly Reference[] }) {
  const { id, name, seconds } = reference;
  const track = useSyncExternalStore(song.subscribe, song.get)?.track;
  const [heard, setHeard] = useState<Heard>();
  /** As it is dragged, before it is kept. */
  const [dragged, setDragged] = useState<Part>();
  const [near, setNear] = useState(false);
  const [loop, setLoop] = useState(true);
  const [says, setSays] = useState<Said>();
  const [busy, setBusy] = useState(false);
  /** Stops the search that is going on. */
  const [search, setSearch] = useState<AbortController>();
  const last = useRef<{ of: string; score: number }>(undefined);
  const part = dragged ?? reference;
  const playing = useSyncExternalStore(hearing.subscribe, hearing.get);
  const plays = playing?.id === id && !playing.instead;
  useSyncExternalStore(matching.subscribe, matching.get);
  const db = trimOf("reference", track?.id);
  const fail = (error: unknown) => setSays({ wrong: true, text: saying(error) });

  useEffect(() => {
    let gone = false;
    hear(id).then(
      (heard) => !gone && setHeard(heard),
      (error: unknown) => !gone && fail(error),
    );
    return () => {
      gone = true;
      if (!hearing.get()?.instead) stopReference();
    };
  }, [id]);

  const toggle = () => {
    if (plays) stopReference();
    else playReference({ ...reference, ...part }, { loop, instead: false, db }).catch(fail);
  };
  // One that loops follows as the part is dragged.
  const { start, length } = part;
  useEffect(() => {
    if (!plays) return;
    if (playing.loop !== loop) stopReference();
    else followReference({ start, length }, db);
  }, [plays, start, length, loop, db]);

  const keep = async (to: Part) => {
    await setPart(id, to).catch(fail);
    setDragged(undefined);
  };
  const score = async () => {
    if (!track) return;
    setBusy(true);
    setSays(undefined);
    try {
      await flush();
      const found = await compare(wholeTrack(track), reference);
      const of = `${track.id} ${id} ${reference.start} ${reference.length}`;
      const more = last.current?.of === of ? found.score - last.current.score : 0;
      last.current = { of, score: found.score };
      const change = Math.abs(more) >= 0.05 ? ` (${more > 0 ? "+" : "−"}${Math.abs(more).toFixed(1)})` : "";
      const how = found.differences.join("; ") || "no difference to speak of";
      const silent = found.warnings.includes("the track is silent");
      const text = `${track.title}: ${found.score.toFixed(1)} of 100${change}. ${how}.`;
      const [warning] = found.warnings;
      setSays({ wrong: silent, text: silent ? "The track is silent." : warning ? `${text} Careful: ${warning}.` : text });
    } catch (error) {
      fail(error);
    }
    setBusy(false);
  };

  const improve = async () => {
    if (!track) return;
    const control = new AbortController();
    setSearch(control);
    let shown = 0;
    const tell = (text: string) => setSays({ wrong: false, text });
    tell("Trying settings…");
    try {
      const found = await seek(track.id, reference, {
        signal: control.signal,
        progress({ done, tries, score }) {
          // A hundred a second would be too many to draw.
          if (performance.now() - shown < 200) return;
          shown = performance.now();
          const left = Math.ceil((1 - done) * SECONDS);
          tell(`${score.toFixed(1)} of 100 after ${tries} tries, ${left} s left.`);
        },
      });
      const { variant, before, after, changed, comparison } = found;
      last.current = undefined;
      const names = Object.keys(changed);
      const what = `${names.length} setting${names.length === 1 ? "" : "s"}`;
      const [warning] = comparison.warnings;
      const text = variant
        ? `${track.title}: from ${before.toFixed(1)} to ${after.toFixed(1)} of 100 with ${what} changed, as variation ${variant}.`
        : `${track.title}: ${before.toFixed(1)} of 100. Nothing nearer was found; another preset may be a better start.`;
      tell(warning ? `${text} Careful: ${warning}.` : text);
    } catch (error) {
      fail(error);
    }
    setSearch(undefined);
  };

  return (
    <>
      <div className="tools" role="toolbar" aria-label="Reference">
        <select
          aria-label="Reference"
          title="Reference"
          value={id}
          onChange={(e) => {
            chooseReference(e.target.value);
            e.target.blur();
          }}
        >
          {all.map((r) => (
            <option key={r.id} value={r.id}>
              {r.name}
            </option>
          ))}
        </select>
        <button type="button" className="quiet" aria-label="Add a reference" title="Add a reference" onClick={pick}>
          <Icon name="add" />
        </button>
        <button
          type="button"
          className="quiet"
          aria-label={`Forget ${name}`}
          title="Forget this reference"
          onClick={() => void removeReference(id).catch(fail)}
        >
          <Icon name="remove" />
        </button>
        <Press
          shape={plays ? "stop" : "play"}
          says={plays ? "Stop the reference" : "Play the reference"}
          disabled={!heard}
          onClick={toggle}
        />
        <Press shape="loop" says="Loop the reference" on={loop} onClick={() => setLoop(!loop)} />
        <Press shape="zoom" says="Zoom to the part that counts" on={near} onClick={() => setNear(!near)} />
        <Field
          says="Where the part starts, in seconds"
          unit="from"
          className="tempo from"
          value={part.start}
          above={-0.001}
          step={0.1}
          onChange={(start) => void keep({ start, length: Math.min(part.length, seconds - start) })}
        />
        <Field
          says="How long the part is, in seconds"
          unit="s long"
          className="tempo"
          value={part.length}
          step={0.1}
          onChange={(length) => void keep({ start: part.start, length })}
        />
        <button type="button" className="compare" disabled={busy || !!search || !heard || !track} onClick={() => void score()}>
          {busy ? "Comparing…" : "Compare"}
        </button>
        <button
          type="button"
          className="improve"
          title={`Tries other settings of this sound for up to ${SECONDS} seconds, and makes the nearest a variation`}
          disabled={busy || !heard || !track}
          onClick={() => (search ? search.abort() : void improve())}
        >
          {search ? "Stop" : "Get closer"}
        </button>
      </div>
      <Wave heard={heard} seconds={seconds} part={part} near={near} setPart={setDragged} keep={(to) => void keep(to)} />
      {says && (
        <p className={says.wrong ? "says wrong" : "says"} role="status">
          {says.text}
        </p>
      )}
    </>
  );
}

function Wave(props: {
  heard: Heard | undefined;
  seconds: number;
  part: Part;
  /** Whether it shows what is around the part, or all of the file. */
  near: boolean;
  setPart: (part: Part) => void;
  keep: (part: Part) => void;
}) {
  const { heard, seconds, part, near, setPart, keep } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  /** What is on show, which stays put while the part is dragged. */
  const window = useRef({ from: 0, to: seconds });
  const drag = useRef<{ fixed: number; at: number; moved: boolean }>(undefined);
  if (!drag.current) {
    const around = part.length / 4;
    window.current = near
      ? { from: Math.max(0, part.start - around), to: Math.min(seconds, part.start + part.length + around) }
      : { from: 0, to: seconds };
  }
  const { from, to } = window.current;
  const xOf = (time: number) => ((time - from) / (to - from)) * size.width;

  useEffect(() => {
    const box = canvas.current!.parentElement!;
    const watcher = new ResizeObserver(() => setSize({ width: box.clientWidth, height: box.clientHeight }));
    watcher.observe(box);
    return () => watcher.disconnect();
  }, []);

  useEffect(() => {
    const { width, height } = size;
    if (!width) return;
    const pen = begin(canvas.current!, size);
    const colours = readColours(canvas.current!);
    const [left, right] = [xOf(part.start), xOf(part.start + part.length)];
    pen.fillStyle = colours.raised;
    pen.fillRect(left, 0, right - left, height);
    if (heard) {
      const { peaks, audio } = heard;
      const most = peaks.reduce((m, v) => Math.max(m, Math.abs(v)), 0.001);
      const perPixel = ((to - from) * audio.sampleRate) / BLOCK / width;
      const first = (from * audio.sampleRate) / BLOCK;
      for (let x = 0; x < width; x += 1) {
        let [low, high] = [0, 0];
        const end = Math.max(first + x * perPixel + 1, first + (x + 1) * perPixel);
        for (let i = Math.floor(first + x * perPixel); i < end && 2 * i < peaks.length; i += 1) {
          low = Math.min(low, peaks[2 * i]!);
          high = Math.max(high, peaks[2 * i + 1]!);
        }
        const scale = (height / 2 - 2) / most;
        pen.fillStyle = x >= left && x < right ? colours.accent : colours.quiet;
        pen.fillRect(x, height / 2 - high * scale, 1, Math.max(1, (high - low) * scale));
      }
    }
    pen.fillStyle = colours.text;
    pen.fillRect(left, 0, 2, height);
    pen.fillRect(right - 2, 0, 2, height);
  });

  const timeAt = (e: PointerEvent) => {
    const x = e.clientX - canvas.current!.getBoundingClientRect().left;
    return Math.min(seconds, Math.max(0, from + (x / size.width) * (to - from)));
  };
  const down = (e: PointerEvent) => {
    if (!heard || e.button || drag.current) return;
    const at = timeAt(e);
    const end = part.start + part.length;
    const [toStart, toEnd] = [part.start, end].map((edge) => Math.abs(xOf(edge) - xOf(at)));
    // Near an edge it moves that, and elsewhere it marks out another part.
    const fixed = Math.min(toStart!, toEnd!) > REACH ? at : toStart! < toEnd! ? end : part.start;
    drag.current = { fixed, at: e.clientX, moved: false };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const move = (e: PointerEvent) => {
    const now = drag.current;
    if (!now) return;
    now.moved ||= Math.abs(e.clientX - now.at) > 3;
    if (!now.moved) return;
    const at = timeAt(e);
    const long = Math.min(LONGEST_PART, Math.max(SHORTEST, Math.abs(at - now.fixed)));
    const start = Math.min(seconds - long, Math.max(0, at < now.fixed ? now.fixed - long : now.fixed));
    setPart({ start, length: long });
  };
  const up = () => {
    const moved = drag.current?.moved;
    drag.current = undefined;
    if (moved) keep({ start: part.start, length: part.length });
  };
  return (
    <div className="wave">
      <canvas
        ref={canvas}
        role="img"
        aria-label={`The reference's wave, ${seconds.toFixed(2)} seconds. Drag to mark the part that counts.`}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
      />
    </div>
  );
}
