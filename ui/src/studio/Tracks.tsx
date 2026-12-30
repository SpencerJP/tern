// The list of tracks, which is also the mixer.

import { type RefObject, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import { attempt } from "./actions";
import { Press } from "./controls";
import type { Settings, TrackInfo } from "./generated/song";
import { hueOf } from "./drawSong";
import { Menu } from "./Menu";
import { Place } from "./Place";
import { panAt, side, valueAt, volumeAt } from "./lanes";
import { type Freezing, freezing } from "./freeze";
import { audioLoad, takenOver, takePeaks, touch } from "./player";
import { choose } from "./song";
import { startReorder } from "./reorder";
import { useAt } from "./useAt";

/** The ends of a volume slider in dB. The low one stands for silence. */
const LOW = -60;
const HIGH = 12;
/** What the song holds for silence. */
const SILENT = -70;
/** How fast a meter falls, in dB a second. */
const FALL = 40;

const place = (db: number) => Math.max(0, Math.min(1, (db - LOW) / (HIGH - LOW)));

const loudness = (db: number) => (db <= LOW ? "-inf" : db.toFixed(1));

/** Draws every meter there is, without React: they change at every frame. */
function useMeters(list: { current: HTMLElement | null }) {
  useEffect(() => {
    const shown = new Map<Element, number>();
    let before = performance.now();
    let frame = 0;
    const paint = (now: number) => {
      frame = requestAnimationFrame(paint);
      const fall = (Math.max(0, now - before) / 1000) * FALL;
      before = now;
      for (const meter of list.current!.querySelectorAll<HTMLElement>("[data-meter]")) {
        const loud = takePeaks(Number(meter.dataset.meter));
        [...meter.children].forEach((bar, i) => {
          const last = shown.get(bar) ?? LOW;
          const db = Math.max(LOW, last - fall, 20 * Math.log10(loud[i]! || 1e-9));
          if (db === last) return;
          shown.set(bar, db);
          (bar as HTMLElement).style.transform = `scaleX(${place(db)})`;
          // Above this the browser cuts the tops off. Only the whole mix is held to it.
          bar.classList.toggle("over", db > 0 && meter.dataset.meter === "0");
        });
      }
    };
    frame = requestAnimationFrame(paint);
    return () => cancelAnimationFrame(frame);
  }, []);
}

const Meter = ({ track }: { track: number }) => (
  <span className="meter" data-meter={track} aria-hidden>
    <i />
    <i />
  </span>
);

/** A slider whose every drag, or press of a key, is one step to undo. Twice on it puts it back. */
function Slider(props: {
  says: string;
  value: number;
  shown: string;
  range: readonly [low: number, high: number, step: number];
  usual: number;
  className: string;
  onBegin: () => void;
  onChange: (value: number, join: boolean) => void;
}) {
  const { says, value, shown, range, usual, className, onBegin, onChange } = props;
  const begun = useRef(false);
  const begin = () => {
    begun.current = false;
    onBegin();
  };
  return (
    <input
      type="range"
      className={className}
      aria-label={says}
      aria-valuetext={shown}
      title={`${says}: ${shown}. Double-click to reset.`}
      min={range[0]}
      max={range[1]}
      step={range[2]}
      value={value}
      onPointerDown={begin}
      onKeyDown={(e) => !e.repeat && begin()}
      // Letters and arrows go back to the notes.
      onPointerUp={(e) => e.currentTarget.blur()}
      onDoubleClick={() => onChange(usual, false)}
      onChange={(e) => {
        onChange(Number(e.target.value), begun.current);
        begun.current = true;
      }}
    />
  );
}

const FROST: Record<Freezing, string> = {
  playing: "Frozen",
  making: "Being frozen; it plays live until then",
  held: "To be frozen; it plays live while its sound is being changed",
  failed: "Could not be frozen; it plays live",
};

/** Says how far a track is with being frozen. */
function Frost({ track }: { track: number }) {
  const state = useSyncExternalStore(freezing.subscribe, freezing.get).get(track) ?? "making";
  return (
    <i className={`frost ${state}`} role="img" aria-label={FROST[state]} title={FROST[state]}>
      <Icon name="freeze" />
    </i>
  );
}

/** How hard the audio thread works. */
function Load() {
  const { share, late } = useSyncExternalStore(audioLoad.subscribe, audioLoad.get);
  return (
    <output
      className={late || share > 0.7 ? "load over" : "load"}
      aria-label="Load"
      title="Load: how much of its time making the sound takes. Near 100% it breaks up: freeze tracks, or turn on Low CPU under More."
    >
      {Math.round(share * 100)}%
    </output>
  );
}

/** Its name, which a click on the chosen track lets you change. Without one it goes by its preset's,
 * and does again once the name is cleared. */
function Name({ track, chosen, onName }: { track: TrackInfo; chosen: boolean; onName: (name: string) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  if (typed === null) {
    return (
      <button
        type="button"
        className="name"
        aria-current={chosen}
        title={chosen ? "Click to rename" : undefined}
        onClick={() => (chosen ? setTyped(track.title) : choose(track.id))}
      >
        <span>{track.title}</span>
        {track.frozen && <Frost track={track.id} />}
      </button>
    );
  }
  return (
    <input
      className="name"
      aria-label="Track name"
      autoFocus
      maxLength={60}
      value={typed}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setTyped(e.target.value)}
      onBlur={() => {
        if (typed !== track.title) onName(typed);
        setTyped(null);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        else if (e.key === "Escape") setTyped(null);
      }}
    />
  );
}

/** Where automation has one of a track's sliders, or null if nothing moves it. */
function useMoved(track: TrackInfo, kind: "volume" | "pan") {
  const taken = useSyncExternalStore(takenOver.subscribe, takenOver.get);
  const lane = track.lanes.find((l) => l.target.kind === kind);
  return useAt((tick) => (lane && !taken.has(lane.id) ? (valueAt(lane.points, tick) ?? null) : null));
}

const settingsOf = ({ name, gain_db, pan, mute, solo, frozen }: TrackInfo): Settings => ({
  name,
  gain_db,
  pan,
  mute,
  solo,
  frozen,
});

const change = (track: TrackInfo, to: Partial<Settings>, join = false) =>
  void attempt({ type: "track.set", track: track.id, settings: { ...settingsOf(track), ...to } }, join);

/** A track's volume, over its meter where there is one. */
export function Volume({ track, metered = false }: { track: TrackInfo; metered?: boolean }) {
  const moved = useMoved(track, "volume");
  const gain_db = moved === null ? track.gain_db : volumeAt(moved);
  return (
    <>
      <div className="volume">
        {metered && <Meter track={track.id} />}
        <Slider
          says={`Volume of ${track.title}`}
          className="gain"
          value={Math.max(LOW, gain_db)}
          shown={`${loudness(gain_db)} dB`}
          range={[LOW, HIGH, 0.5]}
          usual={0}
          onBegin={() => touch(track.id, "volume")}
          onChange={(db, join) => change(track, { gain_db: db <= LOW ? SILENT : db }, join)}
        />
      </div>
      <output>{loudness(gain_db)}</output>
    </>
  );
}

function Row({ track, chosen, hue, rail }: { track: TrackInfo; chosen: boolean; hue: string; rail: boolean }) {
  const { id, title, mute, solo } = track;
  const across = useMoved(track, "pan");
  const pan = across === null ? track.pan : panAt(across);
  const set = (to: Partial<Settings>, join = false) => change(track, to, join);
  return (
    <li
      className={`track${chosen ? " chosen" : ""}${rail && mute ? " silent" : ""}`}
      style={{ borderLeftColor: `var(--${hue})` }}
    >
      <Name track={track} chosen={chosen} onName={(name) => set({ name })} />
      {!rail && (
        <>
          <button
            type="button"
            className="mute"
            aria-label={`Mute ${title}`}
            aria-pressed={mute}
            title="Mute"
            onClick={() => set({ mute: !mute })}
          >
            M
          </button>
          <button
            type="button"
            className="solo"
            aria-label={`Solo ${title}`}
            aria-pressed={solo}
            title="Solo: hear only this, and others with it on"
            onClick={() => set({ solo: !solo })}
          >
            S
          </button>
          <div className="strip">
            <Volume track={track} metered />
            <Slider
              says={`Pan of ${title}`}
              className="pan"
              value={pan}
              shown={side(pan)}
              range={[-1, 1, 0.02]}
              usual={0}
              onBegin={() => touch(id, "pan")}
              // Close to the middle is the middle.
              onChange={(to, join) => set({ pan: Math.abs(to) < 0.05 ? 0 : to }, join)}
            />
          </div>
        </>
      )}
    </li>
  );
}

type Props = {
  tracks: readonly TrackInfo[];
  chosen: number;
  /** The list, which the timeline scrolls along with. */
  rows: RefObject<HTMLUListElement | null>;
  /** How much is above the timeline's rows, in pixels, if that is beside it. */
  roof: number;
  /** Only their names, where there is little room. */
  rail: boolean;
};

/** What is above the rows is as tall as what is above the timeline's, so that they line up. */
export function Tracks({ tracks, chosen, rows, roof, rail }: Props) {
  const list = useRef<HTMLElement>(null);
  useMeters(list);
  const at = tracks.findIndex((t) => t.id === chosen);
  // One chosen from the keyboard, or just added, may be out of sight.
  useEffect(() => {
    list.current?.querySelector(".chosen")?.scrollIntoView({ block: "nearest" });
  }, [chosen, tracks.length]);
  const move = (to: number) => attempt({ type: "track.move", track: chosen, to });
  const track = tracks[at];
  const freeze = () => {
    const settings = track && { ...settingsOf(track), frozen: !track.frozen };
    if (settings) attempt({ type: "track.set", track: chosen, settings });
  };
  const add = () => {
    const after = at < 0 ? null : chosen;
    const [made] = attempt({ type: "track.add", after, pads: null });
    if (made !== undefined) choose(made);
  };
  const adds = (
    <>
      <button type="button" className="quiet" title="Add a synth track under this one" onClick={add}>
        <Icon name="add" />
        Track
      </button>
      <Place name="tracks" track={track} />
    </>
  );
  return (
    <section className={rail ? "tracks rail" : "tracks"} aria-label="Tracks" ref={list}>
      <div className="acts">
        {!rail && adds}
        <Menu says="Tracks" word={rail ? "Tracks" : undefined}>
          {rail && adds}
          <Press
            shape="freeze"
            says="Freeze the track: it plays as a recording, for far less work, and sounds the same"
            on={track?.frozen ?? false}
            disabled={!track}
            onClick={freeze}
          />
          <Press shape="up" says="Move the track up" disabled={at <= 0} onClick={() => move(at - 1)} />
          <Press
            shape="down"
            says="Move the track down"
            disabled={at < 0 || at === tracks.length - 1}
            onClick={() => move(at + 1)}
          />
          <Press
            shape="remove"
            says="Remove the track"
            disabled={at < 0 || tracks.length < 2}
            onClick={() => attempt({ type: "track.remove", track: chosen })}
          />
        </Menu>
      </div>
      {roof > 0 && <div style={{ flex: `0 0 ${roof}px` }} />}
      <ul
        ref={rows}
        onPointerDown={(e) =>
          startReorder(e, ".track", "down", (from, to) => attempt({ type: "track.move", track: tracks[from]!.id, to }))
        }
      >
        {tracks.map((track, i) => (
          <Row key={track.id} track={track} chosen={track.id === chosen} hue={hueOf(i)} rail={rail} />
        ))}
      </ul>
      <div className="output" title="Everything together. Red is too loud: turn some tracks down.">
        Output
        <Meter track={0} />
        <Load />
      </div>
    </section>
  );
}
