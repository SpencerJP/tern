import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { App } from "../App";
import { type Param, store } from "../connection";
import { Icon } from "../Icon";
import { keyboardOctave } from "../keyboard";
import { title } from "../layout";
import { MidiButton } from "../MidiButton";
import { Piano } from "../Piano";
import { Presets } from "../Presets";
import { type Actions, actions, attempt } from "./actions";
import { barOf, type ClipActions, clipActions, describeClips, placeOf } from "./clips";
import { roofOf } from "./drawSong";
import { usePad } from "./drums";
import { DrumSound } from "./DrumSound";
import type { ClipInfo, Pad, SongInfo } from "./generated/song";
import { KITS } from "./kits";
import { keyOf, type Row, rowOf, showLane, shownLanes } from "./lanes";
import { backToLanes, complaints, here, mark, takenOver, toggle, transport } from "./player";
import { record, recording } from "./record";
import { Pads } from "./Pads";
import { describe, Roll } from "./Roll";
import { BAR, GRIDS, SNAPS, type Settings, set, settings, useSettings } from "./settings";
import { choose, notesOf, redo, song, tempoAt, undo } from "./song";
import { Songs } from "./SongPanel";
import { STEP, Steps } from "./Steps";
import { type Dot, Timeline } from "./Timeline";
import { Tracks } from "./Tracks";
import { useAt } from "./useAt";

/** Shown over the page until the sound has started, which takes a tap. */
function Start({ onStart }: { onStart: () => Promise<void> }) {
  const [says, setSays] = useState("Tap to start");
  const [busy, setBusy] = useState(false);
  const start = () => {
    setBusy(true);
    setSays("Starting…");
    onStart().catch((e: unknown) =>
      setSays(`Could not start: ${e instanceof Error ? e.message : String(e)}`),
    );
  };
  return (
    <button type="button" className="start" disabled={busy} onClick={start}>
      {says}
    </button>
  );
}

/** A number to type, or to step with the arrows. */
function Field(props: {
  says: string;
  unit: string;
  className: string;
  value: number;
  onChange: (to: number) => void;
}) {
  const { says, unit, className, value, onChange } = props;
  const [typed, setTyped] = useState<string | null>(null);
  const set = (to: number) => {
    setTyped(null);
    if (Number.isFinite(to) && to > 0 && to !== value) onChange(to);
  };
  const shown = String(Math.round(value * 100) / 100);
  return (
    <label className={className}>
      <input
        aria-label={says}
        title={says}
        inputMode="decimal"
        value={typed ?? shown}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={() => typed !== null && set(Number.parseFloat(typed))}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") setTyped(null);
          else if (e.key === "ArrowUp") set(value + 1);
          else if (e.key === "ArrowDown") set(value - 1);
          else return;
          e.preventDefault();
        }}
      />
      {unit}
    </label>
  );
}

/** What is on show. On a wide screen the tracks always are, beside one of the others. */
type View = "tracks" | "song" | "notes" | "sound";

const wide = window.matchMedia("(min-width: 720px)");
const useWide = () =>
  useSyncExternalStore(
    (listener) => {
      wide.addEventListener("change", listener);
      return () => wide.removeEventListener("change", listener);
    },
    () => wide.matches,
  );

/** Chooses the track so many below the chosen one. */
function step(by: number) {
  const state = song.get();
  const at = state?.info.tracks.findIndex((t) => t.id === state.track?.id) ?? 0;
  const next = state?.info.tracks[at + by];
  if (next) choose(next.id);
}

/** Space plays and Ctrl Z undoes, wherever the focus is but in a field. */
function useShortcuts(synth: boolean) {
  useEffect(() => {
    // Space on a button reached with Tab presses it. One that was clicked does not keep the key.
    let tabbed = false;
    const pointer = () => (tabbed = false);
    const keys = (e: KeyboardEvent) => {
      if (e.key === "Tab") tabbed = true;
      const field =
        (e.target instanceof HTMLInputElement && e.target.type !== "range") ||
        e.target instanceof HTMLSelectElement;
      if (field || !store.get().connected) return;
      const command = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      const undoes = command && (key === "z" || key === "y");
      // The synth's editor undoes its own changes, and scrolls.
      if (synth && (undoes || key.startsWith("page"))) return;
      if (undoes) (key === "y" || e.shiftKey ? redo : undo)();
      else if (key === "pageup") step(-1);
      else if (key === "pagedown") step(1);
      else if (key === " " && !(tabbed && e.target instanceof HTMLButtonElement)) {
        if (!e.repeat) toggle();
      } else if (key === "r" && !command && !e.altKey && !e.repeat) record();
      else if (key === "m" && !command && !e.altKey) {
        set({ metronome: !settings.get().metronome });
      } else if (key === "l" && !command && !e.altKey) {
        const loop = song.get()?.info.loop;
        if (loop) attempt({ type: "loop", ...loop, on: !loop.on });
      } else return;
      e.preventDefault();
    };
    // A clicked button would still answer to Space when it is let go.
    const release = (e: KeyboardEvent) => {
      if (e.key === " " && !tabbed && e.target instanceof HTMLButtonElement) e.preventDefault();
    };
    window.addEventListener("pointerdown", pointer, true);
    window.addEventListener("keydown", keys);
    window.addEventListener("keyup", release);
    return () => {
      window.removeEventListener("pointerdown", pointer, true);
      window.removeEventListener("keydown", keys);
      window.removeEventListener("keyup", release);
    };
  }, [synth]);
}

/** While a drum track is on show, the computer keyboard's A is its first pad. */
function usePadKeys(drums: boolean) {
  useEffect(() => {
    if (!drums) return;
    const before = keyboardOctave.get();
    keyboardOctave.set(1);
    return () => keyboardOctave.set(before);
  }, [drums]);
}

/** The pads of a drum track as one of the kits, or as it has been made its own. */
function Kit({ track, pads }: { track: number; pads: readonly Pad[] }) {
  const sounds = (all: readonly Pad[]) => JSON.stringify(all.map((p) => [p.note, p.source.kind === "tern" ? p.source.patch : p.source.kind === "sample" ? p.source.sound : ""]));
  const now = sounds(pads);
  const found = KITS.find((kit) => sounds(kit.pads) === now)?.name ?? "";
  return (
    <div className="kit">
      <select
        aria-label="Kit"
        title="The sounds of the pads. Choosing a kit keeps the steps."
        value={found}
        onChange={(e) => {
          const kit = KITS.find((k) => k.name === e.target.value);
          if (kit) attempt({ type: "drums.kit", track, pads: [...kit.pads] });
          e.target.blur();
        }}
      >
        {!found && <option value="">Your own kit</option>}
        {KITS.map((kit) => (
          <option key={kit.name} value={kit.name}>
            {kit.name}
          </option>
        ))}
      </select>
    </div>
  );
}

/** For a drum track's steps: the clip's loop and swing, and the piano roll. */
function StepTools({ clip, bar, pads }: { clip: ClipInfo; bar: number; pads: readonly Pad[] }) {
  const chosen = usePad(pads);
  const clear = () => {
    const notes = notesOf(clip.id);
    const ids = Array.from({ length: notes.count }, (_, i) => i).filter((i) => notes.note(i) === chosen?.note).map(notes.id);
    if (ids.length) attempt({ type: "notes.remove", clip: clip.id, ids });
  };
  const quantise = () => {
    const notes = notesOf(clip.id);
    const off = Array.from({ length: notes.count }, (_, i) => notes.whole(i)).filter((n) => n.at % STEP);
    const moved = off.map((n) => {
      // Played just before the loop came round, it was meant for the start.
      const at = (Math.round(n.at / STEP) * STEP) % clip.loop;
      return { ...n, at, length: Math.min(n.length, clip.loop - at) };
    });
    if (moved.length) attempt({ type: "notes.change", clip: clip.id, notes: moved });
  };
  return (
    <div className="tools" role="toolbar" aria-label="Steps">
      <Loop clip={clip} bar={bar} />
      {/* Not a span, which a narrow screen takes for a button's word and hides. */}
      <div title="Holds back every second sixteenth. 50 is straight and 67 a triplet shuffle.">
        <Field
          says="Swing of this clip, 50 to 75"
          unit="% swing"
          className="bars"
          value={clip.swing}
          onChange={(swing) => attempt({ type: "clip.swing", clip: clip.id, swing: Math.round(Math.min(75, Math.max(50, swing))) })}
        />
      </div>
      <button type="button" className="quiet" title={`Take away all of ${chosen?.name ?? "the pad"}'s steps in this clip`} onClick={clear}>
        Clear pad
      </button>
      <button type="button" className="quiet" title="Move the hits that are between steps onto the nearest" onClick={quantise}>
        Quantise
      </button>
      <button type="button" className="quiet" title="Show these notes on the piano roll, to place them between the steps" onClick={() => set({ roll: true })}>
        Piano roll
      </button>
    </div>
  );
}

const SHAPES = {
  play: "M7 4v16l13-8z",
  stop: "M6 6h12v12H6z",
  record: "M12 19a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
  metronome: "M9 3h6l4 18H5L9 3ZM7 15h10M12 15l6-10",
  loop: "M17 2l4 4-4 4M21 6H7a4 4 0 0 0-4 4v1M7 22l-4-4 4-4M3 18h14a4 4 0 0 0 4-4v-1",
  draw: "M4 20l1-5L16 4l4 4L9 19l-5 1Z",
  select: "M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M11 4h2M11 20h2M4 11v2M20 11v2",
  copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  paste: "M8 5H5v15h14V5h-3M9 3h6v4H9zM12 11v6M9 14h6",
  duplicate: "M3 8h8v8H3zM15 8h6v8h-6M13 12h.01",
  quantise: "M5 3v18M12 3v18M19 3v18M5 8h5M12 15h5",
  split: "M12 3v18M8 8l-4 4 4 4M16 8l4 4-4 4",
  around: "M4 5v14M20 5v14M4 9h16M8 15h8",
  velocity: "M5 20v-7M10 20V6M15 20v-9M20 20V4",
  automation: "M3 18l5-9 6 5 7-10M8 9h.01M14 14h.01",
  tempo: "M6 3v18M6 4h12l-3 4 3 4H6",
  point: "M3 17l7-7 11 5M10 10h.01M17 3v6M14 6h6",
};

/** A button that is only a picture, or a picture and a word. `on` makes it a switch. */
function Press(props: {
  shape: keyof typeof SHAPES;
  says: string;
  /** Its shortcut. */
  hotkey?: string;
  word?: string;
  on?: boolean;
  className?: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  const { shape, says, hotkey, word, on, className = "", disabled, onClick } = props;
  return (
    <button
      type="button"
      className={`press quiet ${className}`}
      aria-label={says}
      aria-pressed={on}
      title={hotkey ? `${says} (${hotkey})` : says}
      disabled={disabled}
      onClick={onClick}
    >
      <svg className="icon" viewBox="0 0 24 24" aria-hidden>
        <path d={SHAPES[shape]} />
      </svg>
      {word && <span>{word}</span>}
    </button>
  );
}

/** What to snap to. */
function Snap(props: {
  says: string;
  options: readonly (readonly [string, number])[];
  value: number;
  onChange: (ticks: number) => void;
}) {
  return (
    <select
      aria-label={props.says}
      title={props.says}
      value={props.value}
      onChange={(e) => {
        props.onChange(Number(e.target.value));
        // Letters would go on choosing from it instead of playing notes.
        e.target.blur();
      }}
    >
      {props.options.map(([name, ticks]) => (
        <option key={ticks} value={ticks}>
          {name}
        </option>
      ))}
    </select>
  );
}

const Delete = ({ disabled, onClick }: { disabled: boolean; onClick: () => void }) => (
  <button
    type="button"
    className="quiet"
    aria-label="Delete"
    title="Delete (Del)"
    disabled={disabled}
    onClick={onClick}
  >
    <Icon name="remove" />
  </button>
);

/** How much of a clip repeats. */
function Loop({ clip, bar }: { clip: ClipInfo; bar: number }) {
  const to = (loop: number, fill: boolean) =>
    attempt({ type: "clip.loop", clip: clip.id, loop: Math.max(30, Math.round(loop)), fill });
  return (
    <>
      <Field
        says="How many bars of this clip repeat"
        unit="bars"
        className="bars"
        value={clip.loop / bar}
        onChange={(bars) => to(bars * bar, false)}
      />
      <button
        type="button"
        className="quiet"
        aria-label="Double the clip's loop, with its notes"
        title="Double the clip's loop, with its notes"
        onClick={() => to(clip.loop * 2, true)}
      >
        ×2
      </button>
    </>
  );
}

/** What a track's lane can move, with what has a lane already at the top. */
function LanePicker({ row, params }: { row: Row; params: ReadonlyMap<string, Param> }) {
  const name = (key: string) =>
    key === "volume" ? "Volume" : key === "pan" ? "Pan" : (params.get(key)?.name ?? key);
  const groups = new Map<string, string[]>([["Automated", []], ["Track", ["volume", "pan"]]]);
  for (const { target } of row.track.lanes) groups.get("Automated")!.push(keyOf(target));
  for (const id of params.keys()) {
    const [first, second] = id.split(".");
    const slot = title((first === "fx" ? second : first)!);
    groups.set(slot, [...(groups.get(slot) ?? []), id]);
  }
  const mine = groups.get("Automated")!;
  return (
    <select
      className="lane"
      aria-label="What to automate"
      title="What to automate. Touching a knob or a slider shows its automation too."
      value={row.key}
      onChange={(e) => {
        showLane(row.track.id, e.target.value);
        e.target.blur();
      }}
    >
      {[...groups].map(([label, keys]) => {
        const left = keys.filter((key) => label === "Automated" || !mine.includes(key));
        return left.length ? (
          <optgroup key={label} label={label}>
            {left.map((key) => (
              <option key={key} value={key}>
                {name(key)}
              </option>
            ))}
          </optgroup>
        ) : null;
      })}
    </select>
  );
}

/** Adds a tempo change where the playhead is, or takes away the one there. */
function TempoTool({ info }: { info: SongInfo }) {
  const there = useAt((tick) => info.tempo.findIndex((t) => t.at === tick));
  const press = () => {
    const at = mark();
    if (at > 0 && info.tempo.some((t) => t.at === at)) return attempt({ type: "tempo.remove", at });
    // At the start there always is one, and typing in the field changes it.
    if (at > 0) attempt({ type: "tempo.set", at, bpm: tempoAt(info.tempo, at).bpm });
    document.querySelector<HTMLInputElement>(".tempo input")?.focus();
  };
  return (
    <Press
      shape="tempo"
      word="Tempo"
      says={there > 0 ? "Remove the tempo change at the playhead" : "Change the tempo from the playhead on"}
      on={there > 0}
      onClick={press}
    />
  );
}

const AutomationTool = ({ on }: { on: boolean }) => (
  <Press
    shape="automation"
    word="Automation"
    says={on ? "Back to the clips" : "Automation: draw how knobs, volume and pan move"}
    on={on}
    onClick={() => set({ automation: !on })}
  />
);

function LaneTools(props: {
  row: Row | undefined;
  params: ReadonlyMap<string, Param>;
  info: SongInfo;
  grid: number;
  dot: boolean;
}) {
  const { row, params, info, grid, dot } = props;
  // As if it were typed on the timeline, which knows what is chosen.
  const type = (key: string) => window.dispatchEvent(new KeyboardEvent("keydown", { key }));
  return (
    <div className="tools" role="toolbar" aria-label="Automation">
      <AutomationTool on />
      {row && <LanePicker row={row} params={params} />}
      <Snap says="Snap points to" options={GRIDS} value={grid} onChange={(grid) => set({ grid })} />
      <Press
        shape="point"
        word="Point"
        says="Add a point at the playhead"
        hotkey="Enter"
        disabled={!row}
        onClick={() => type("Enter")}
      />
      <Delete disabled={!dot} onClick={() => type("Delete")} />
      <button
        type="button"
        className="quiet"
        title="Remove all of this automation"
        disabled={!row?.lane}
        onClick={() => row?.lane && attempt({ type: "lane.remove", lane: row.lane.id })}
      >
        Clear
      </button>
      <TempoTool info={info} />
    </div>
  );
}

/** The tempo where the playhead is. */
function TempoField({ info }: { info: SongInfo }) {
  const bpm = useAt((tick) => tempoAt(info.tempo, tick).bpm);
  return (
    <Field
      says="Tempo in beats a minute"
      unit="BPM"
      className="tempo"
      value={bpm}
      onChange={(bpm) => attempt({ type: "tempo.set", at: tempoAt(info.tempo, here()).at, bpm })}
    />
  );
}

function ClipTools(props: {
  info: SongInfo;
  does: ClipActions;
  grid: number;
  several: boolean;
  setSeveral: (on: boolean) => void;
  onOpen: () => void;
}) {
  const { info, does, grid, several, setSeveral, onOpen } = props;
  const none = !does.all.length;
  return (
    <div className="tools" role="toolbar" aria-label="Clips">
      <button type="button" className="quiet" title="Add a clip at the playhead" onClick={() => does.add()}>
        <Icon name="add" />
        Clip
      </button>
      <Press
        shape="select"
        word="Several"
        says="Several: tap clips, or drag a box around them"
        on={several}
        onClick={() => setSeveral(!several)}
      />
      <Snap says="Snap clips to" options={GRIDS} value={grid} onChange={(grid) => set({ grid })} />
      <Press shape="draw" word="Notes" says="Open the clip's notes" disabled={none} onClick={onOpen} />
      <Press shape="split" word="Split" says="Split at the playhead" hotkey="Ctrl E" onClick={does.split} />
      <Delete disabled={none} onClick={does.remove} />
      <Press
        shape="duplicate"
        says="Duplicate"
        hotkey="Ctrl D"
        disabled={none}
        onClick={does.duplicate}
      />
      <Press shape="copy" says="Copy" hotkey="Ctrl C" disabled={none} onClick={does.copy} />
      <Press shape="paste" says="Paste at the playhead" hotkey="Ctrl V" onClick={does.paste} />
      <Press
        shape="around"
        says={none ? "Loop the whole song" : "Loop the chosen clips"}
        hotkey="Ctrl L"
        onClick={does.loop}
      />
      <AutomationTool on={false} />
      <TempoTool info={info} />
    </div>
  );
}

function Tools(props: {
  does: Actions;
  settings: Settings;
  any: boolean;
  clip: ClipInfo;
  bar: number;
  /** A drum track's, which has steps to go back to. */
  drums: boolean;
}) {
  const { does, settings, any, clip, bar, drums } = props;
  const { tool, snap, velocity } = settings;
  const none = !does.all.length;
  return (
    <div className="tools" role="toolbar" aria-label="Notes">
      {drums && (
        <button type="button" className="quiet" title="Back to the steps" onClick={() => set({ roll: false })}>
          Steps
        </button>
      )}
      <Press
        shape="draw"
        word="Draw"
        says="Draw: tap to add notes"
        hotkey="B"
        on={tool === "draw"}
        onClick={() => set({ tool: "draw" })}
      />
      <Press
        shape="select"
        word="Select"
        says="Select: drag a box around notes"
        hotkey="B"
        on={tool === "select"}
        onClick={() => set({ tool: "select" })}
      />
      <Snap says="Snap notes to" options={SNAPS} value={snap} onChange={(snap) => set({ snap })} />
      <Loop clip={clip} bar={bar} />
      <Press
        shape="quantise"
        word="Quantise"
        says={none ? "Quantise every note" : "Quantise the chosen notes"}
        hotkey="Q"
        disabled={!any}
        onClick={does.quantise}
      />
      <Delete disabled={none} onClick={() => does.remove()} />
      <Press
        shape="duplicate"
        says="Duplicate"
        hotkey="Ctrl D"
        disabled={none}
        onClick={does.duplicate}
      />
      <Press shape="copy" says="Copy" hotkey="Ctrl C" disabled={none} onClick={does.copy} />
      <Press shape="paste" says="Paste at the playhead" hotkey="Ctrl V" onClick={does.paste} />
      <Press
        shape="velocity"
        says="Show velocities"
        on={velocity}
        onClick={() => set({ velocity: !velocity })}
      />
    </div>
  );
}

export function Studio({ onStart }: { onStart: () => Promise<void> }) {
  const { connected, presets, patch, error, params } = useSyncExternalStore(store.subscribe, store.get);
  const complaint = useSyncExternalStore(complaints.subscribe, complaints.get);
  const state = useSyncExternalStore(song.subscribe, song.get);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const armed = useSyncExternalStore(recording.subscribe, recording.get);
  const prefs = useSettings();
  const roomy = useWide();
  const [wanted, setView] = useState<View>("notes");
  const view = roomy && wanted === "tracks" ? "notes" : wanted;
  const pads = state?.track?.pads;
  /** Whether the synth's editor is on show, which has its own undo, presets and keyboard. */
  const synthView = view === "sound" && !pads;
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const [several, setSeveral] = useState(false);
  const [dot, setDot] = useState<Dot | null>(null);
  const taken = useSyncExternalStore(takenOver.subscribe, takenOver.get);
  useSyncExternalStore(shownLanes.subscribe, shownLanes.get);
  const rows = useRef<HTMLUListElement>(null);
  const shown = state?.track?.id;
  const open = state?.clip?.id;
  const opened = state?.opened;
  useEffect(() => setChosen(new Set()), [shown, open, opened]);
  useEffect(() => setPicked(new Set()), [opened]);
  useEffect(() => setDot(null), [shown, opened]);
  useShortcuts(synthView);
  usePadKeys(Boolean(pads));
  const synth = useRef<HTMLDivElement>(null);
  if (!state) return null;
  const { info, track, clip, notes } = state;
  const { loop } = info;
  const bar = barOf(info);
  const does = view === "notes" && clip && actions(state, clip, chosen, prefs.snap, setChosen);
  const grid = prefs.grid === BAR ? bar : prefs.grid;
  const clips = clipActions(state, picked, grid, setPicked);
  const inSong = view === "song";
  const { automation } = prefs;
  // The synth last on show may have left its own behind.
  const knobs = pads ? new Map<string, Param>() : params;
  const lane = automation && track ? rowOf(track, true, knobs) : undefined;
  const point = dot && lane && dot.track === track?.id && dot.key === lane.key ? lane.points[dot.index] : undefined;
  const drawn = lane && `${lane.scale.name} of ${track!.title}${point ? ` at ${placeOf(info, point.at)}: ${lane.scale.say(point.value)}` : ""}`;
  const says = inSong ? (drawn ?? describeClips(info, clips.all)) : `${track?.title}: ${describe(state, chosen) || `${notes.count} note${notes.count === 1 ? "" : "s"}`}`;
  const views: [View, string][] = [
    ["song", "Song"],
    ["notes", "Notes"],
    ["sound", "Sound"],
  ];
  if (!roomy) views.unshift(["tracks", "Tracks"]);
  const roll = (
    <>
      {pads && !prefs.roll && clip && clip.loop > 0 ? (
        <>
          <StepTools clip={clip} bar={bar} pads={pads} />
          <div className="desk">
            <Steps key={`${opened} ${clip.id}`} state={state} clip={clip} pads={pads} settings={prefs} />
          </div>
        </>
      ) : does && clip && clip.loop > 0 ? (
        <>
          <Tools does={does} settings={prefs} any={notes.count > 0} clip={clip} bar={bar} drums={Boolean(pads)} />
          <div className="desk">
            <Roll
              key={`${opened} ${clip.id}`}
              state={state}
              clip={clip}
              chosen={chosen}
              onChoose={setChosen}
              does={does}
              settings={prefs}
            />
            {!notes.count && !armed && (
              <p className="hint">
                Tap or click the grid to add a note, or press Record and play some.
              </p>
            )}
          </div>
        </>
      ) : clip ? (
        <p>This version cannot show what is in this clip.</p>
      ) : (
        <div className="empty">
          <p>This track has no clips.</p>
          <button type="button" onClick={() => clips.add()}>
            <Icon name="add" />
            Add a clip
          </button>
        </div>
      )}
    </>
  );
  const arrangement = (
    <>
      {automation ? (
        <LaneTools row={lane} params={knobs} info={info} grid={prefs.grid} dot={point !== undefined} />
      ) : (
        <ClipTools
          info={info}
          does={clips}
          grid={prefs.grid}
          several={several}
          setSeveral={setSeveral}
          onOpen={() => setView("notes")}
        />
      )}
      <div className="desk">
        <Timeline
          key={`${opened} ${roomy}`}
          state={state}
          automation={automation}
          dot={dot}
          setDot={setDot}
          picked={picked}
          setPicked={setPicked}
          does={clips}
          grid={grid}
          several={several}
          list={roomy ? rows : null}
          onOpen={() => setView("notes")}
        />
      </div>
    </>
  );
  const sound =
    track && pads ? (
      <DrumSound key={`${opened} ${track.id}`} track={track.id} pads={pads} />
    ) : track && track.patch !== null ? (
      <div
        className="synth"
        ref={synth}
        // Its pages start at their tops, which it sees to itself where it has the whole window.
        onClick={(e) => {
          if (e.target instanceof Element && e.target.closest("[data-tab]")) synth.current!.scrollTop = 0;
        }}
      >
        <App key={`${opened} ${track.id}`} />
      </div>
    ) : (
      <p>This version cannot play this track's instrument.</p>
    );
  return (
    <div className="studio" data-view={view}>
      <header>
        <h1>
          <Icon name="tern" />
          <span>Tern Studio</span>
        </h1>
        {(roomy || view === "tracks") && <Songs />}
        <div className="transport">
          <button
            type="button"
            className="play"
            aria-label={playing ? "Stop" : "Play"}
            title={playing ? "Stop (Space)" : "Play (Space)"}
            onClick={toggle}
          >
            <svg viewBox="0 0 24 24" aria-hidden>
              <path d={SHAPES[playing ? "stop" : "play"]} />
            </svg>
          </button>
          <Press
            shape="record"
            says={armed ? "Stop recording" : "Record"}
            hotkey="R"
            className="record"
            on={armed}
            onClick={record}
          />
          <TempoField info={info} />
          <Press
            shape="metronome"
            says="Metronome"
            hotkey="M"
            on={prefs.metronome}
            onClick={() => set({ metronome: !prefs.metronome })}
          />
          {loop && (
            <Press
              shape="loop"
              says="Loop"
              hotkey="L"
              on={loop.on}
              onClick={() => attempt({ type: "loop", ...loop, on: !loop.on })}
            />
          )}
          {taken.size > 0 && (
            <Press
              shape="automation"
              says="Back to automation: something was moved by hand"
              className="back"
              onClick={backToLanes}
            />
          )}
          {/* The synth's editor has its own of these, and of the presets below. */}
          {!synthView && (
            <>
              <button
                type="button"
                className="quiet"
                aria-label="Undo"
                title="Undo (Ctrl Z)"
                disabled={!info.undo}
                onClick={undo}
              >
                <Icon name="undo" />
              </button>
              <button
                type="button"
                className="quiet"
                aria-label="Redo"
                title="Redo (Ctrl Y)"
                disabled={!info.redo}
                onClick={redo}
              >
                <Icon name="redo" />
              </button>
            </>
          )}
          {synthView && !roomy && <span className="which">{track?.title}</span>}
        </div>
        <div className="views" role="group" aria-label="Show">
          {views.map(([name, says]) => (
            <button key={name} type="button" aria-pressed={view === name} onClick={() => setView(name)}>
              {says}
            </button>
          ))}
        </div>
        {(roomy ? !synthView : view === "tracks") &&
          (track && pads ? (
            <Kit track={track.id} pads={pads} />
          ) : (
            <Presets key={`${opened} ${shown}`} presets={presets} patch={patch} connected={connected} />
          ))}
        {!synthView && <MidiButton />}
      </header>
      {/* The synth's editor shows its own errors. */}
      {(complaint || (error && !synthView)) && (
        <p className="toast error" role="alert">
          {complaint || error}
        </p>
      )}
      <div className="rooms">
        {(roomy || view === "tracks") && <Tracks tracks={info.tracks} chosen={shown ?? 0} rows={rows} roof={roofOf(info)} />}
        {view !== "tracks" && (
          <div className="work">{view === "sound" ? sound : inSong ? arrangement : roll}</div>
        )}
      </div>
      {!synthView && (
        <>
          {pads ? <Pads pads={pads} /> : <Piano />}
          <footer>
            <span role="status">
              {armed ? "Recording. " : ""}
              {says}
            </span>
            <span className="keys">
              {inSong && automation
                ? "Click to add a point. Double-click one to remove it. Drag the line to raise it."
                : inSong
                ? "Double-click to add or open a clip. Drag an end to repeat it."
                : pads && view === "notes" && !prefs.roll
                ? "Pads are on A W S E D F T G. Arrows move in the steps, Enter toggles one. Wheel changes velocity."
                : pads
                ? "Pads are on A W S E D F T G."
                : "Play with A to K. Ctrl and wheel to zoom."}
            </span>
          </footer>
        </>
      )}
      {!connected && <Start onStart={onStart} />}
    </div>
  );
}
