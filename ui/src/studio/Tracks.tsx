// The list of tracks, which is also the mixer.

import { type RefObject, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon, type IconName } from "../Icon";
import { attempt } from "./actions";
import type { Settings, TrackInfo } from "./generated/song";
import { hueOf } from "./drawSong";
import { KITS } from "./kits";
import { panAt, showLane, side, valueAt, volumeAt } from "./lanes";
import { type Freezing, freezing } from "./freeze";
import { audioLoad, takenOver, takePeaks } from "./player";
import { set as prefer, useSettings } from "./settings";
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
  const { light } = useSettings();
  const says = "Light: fewer voices while playing, for a slow device. Files are made in full.";
  return (
    <>
      <output
        className={late || share > 0.7 ? "load over" : "load"}
        aria-label="Load"
        title="How much of its time making the sound takes. Near 100% it breaks up: freeze tracks, or turn on Light."
      >
        {Math.round(share * 100)}%
      </output>
      <button type="button" className="light" aria-pressed={light} title={says} onClick={() => prefer({ light: !light })}>
        Light
      </button>
    </>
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

function Row({ track, chosen, hue }: { track: TrackInfo; chosen: boolean; hue: string }) {
  const { id, title, mute, solo } = track;
  const [volume, across] = [useMoved(track, "volume"), useMoved(track, "pan")];
  const gain_db = volume === null ? track.gain_db : volumeAt(volume);
  const pan = across === null ? track.pan : panAt(across);
  const set = (change: Partial<Settings>, join = false) => {
    attempt({ type: "track.set", track: id, settings: { ...settingsOf(track), ...change } }, join);
  };
  return (
    <li
      className={chosen ? "track chosen" : "track"}
      style={{ borderLeftColor: `var(--${hue})` }}
    >
      <Name track={track} chosen={chosen} onName={(name) => set({ name })} />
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
        <div className="volume">
          <Meter track={id} />
          <Slider
            says={`Volume of ${title}`}
            className="gain"
            value={Math.max(LOW, gain_db)}
            shown={`${loudness(gain_db)} dB`}
            range={[LOW, HIGH, 0.5]}
            usual={0}
            onBegin={() => showLane(id, "volume")}
            onChange={(db, join) => set({ gain_db: db <= LOW ? SILENT : db }, join)}
          />
        </div>
        <output>{loudness(gain_db)}</output>
        <Slider
          says={`Pan of ${title}`}
          className="pan"
          value={pan}
          shown={side(pan)}
          range={[-1, 1, 0.02]}
          usual={0}
          onBegin={() => showLane(id, "pan")}
          // Close to the middle is the middle.
          onChange={(to, join) => set({ pan: Math.abs(to) < 0.05 ? 0 : to }, join)}
        />
      </div>
    </li>
  );
}

type Props = {
  tracks: readonly TrackInfo[];
  chosen: number;
  /** The list, which the timeline scrolls along with. */
  rows: RefObject<HTMLUListElement | null>;
  /** How much is above the timeline's rows, in pixels. */
  roof: number;
};

/** What is above the rows is as tall as what is above the timeline's, so that they line up. */
export function Tracks({ tracks, chosen, rows, roof }: Props) {
  const list = useRef<HTMLElement>(null);
  useMeters(list);
  const at = tracks.findIndex((t) => t.id === chosen);
  // One chosen from the keyboard, or just added, may be out of sight.
  useEffect(() => {
    list.current?.querySelector(".chosen")?.scrollIntoView({ block: "nearest" });
  }, [chosen, tracks.length]);
  const act = (icon: IconName, says: string, disabled: boolean, onClick: () => void) => (
    <button
      type="button"
      className="quiet"
      aria-label={says}
      title={says}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} />
    </button>
  );
  const move = (to: number) => attempt({ type: "track.move", track: chosen, to });
  const track = tracks[at];
  const freeze = () => {
    const settings = track && { ...settingsOf(track), frozen: !track.frozen };
    if (settings) attempt({ type: "track.set", track: chosen, settings });
  };
  const add = (drums = false) => {
    const after = at < 0 ? null : chosen;
    const [made] = attempt({ type: "track.add", after, pads: drums ? [...KITS[0]!.pads] : null });
    if (made !== undefined) choose(made);
  };
  return (
    <section className="tracks" aria-label="Tracks" ref={list}>
      <div className="acts">
        <button type="button" className="quiet" title="Add a synth track under this one" onClick={() => add()}>
          <Icon name="add" />
          Track
        </button>
        <button type="button" className="quiet" title="Add a drum track under this one" onClick={() => add(true)}>
          <Icon name="add" />
          Drums
        </button>
        <button
          type="button"
          className="quiet"
          aria-label="Freeze the track"
          aria-pressed={track?.frozen ?? false}
          title="Freeze the track: it plays as a recording, for far less work, and sounds the same"
          disabled={!track}
          onClick={freeze}
        >
          <Icon name="freeze" />
        </button>
        {act("up", "Move the track up", at <= 0, () => move(at - 1))}
        {act("down", "Move the track down", at < 0 || at === tracks.length - 1, () => move(at + 1))}
        {act("remove", "Remove the track", at < 0 || tracks.length < 2, () =>
          attempt({ type: "track.remove", track: chosen }),
        )}
      </div>
      <div
        className="output"
        style={{ flexBasis: roof }}
        title="Everything together. Red is too loud: turn some tracks down."
      >
        Output
        <Meter track={0} />
        <Load />
      </div>
      <ul
        ref={rows}
        onPointerDown={(e) =>
          startReorder(e, ".track", "down", (from, to) => attempt({ type: "track.move", track: tracks[from]!.id, to }))
        }
      >
        {tracks.map((track, i) => (
          <Row key={track.id} track={track} chosen={track.id === chosen} hue={hueOf(i)} />
        ))}
      </ul>
    </section>
  );
}
