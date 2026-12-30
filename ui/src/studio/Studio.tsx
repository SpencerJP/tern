import { type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { App } from "../App";
import { store } from "../connection";
import { Icon } from "../Icon";
import { keyboardOctave } from "../keyboard";
import { MidiButton } from "../MidiButton";
import { Piano } from "../Piano";
import { Presets } from "../Presets";
import { GuideLink } from "./GuideLink";
import { type Actions, actions, attempt } from "./actions";
import { barOf, type ClipActions, clipActions, describeClips } from "./clips";
import { Field, Press, SHAPES } from "./controls";
import { roofOf } from "./drawSong";
import { instrumentOf, layerView, type View } from "./feature";
import type { ClipInfo, SongInfo } from "./generated/song";
import { complaints, here, mark, toggle, transport } from "./player";
import { record, recording } from "./record";
import { Place } from "./Place";
import { describe, Roll } from "./Roll";
import { BAR, GRIDS, SNAPS, type Settings, set, settings, useSettings } from "./settings";
import { choose, redo, song, tempoAt, undo } from "./song";
import { Songs } from "./SongPanel";
import { SoundBar } from "./SoundBar";
import { Timeline } from "./Timeline";
import { Tracks } from "./Tracks";
import { Delete, Loop, Snap } from "./tools";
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
    <>
      <button type="button" className="start" disabled={busy} onClick={start}>
        {says}
      </button>
      <GuideLink />
    </>
  );
}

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
    // Before the first of the changes that the synth's editor undoes comes the turn to this variation,
    // which is the song's. The editor is not to hear of that.
    const turns = (e: KeyboardEvent) => {
      const key = e.key.toLowerCase();
      if (!synth || !(e.ctrlKey || e.metaKey) || (key !== "z" && key !== "y")) return;
      if (e.target instanceof HTMLInputElement && e.target.type !== "range") return;
      const again = key === "y" || e.shiftKey;
      const { history } = store.get();
      const info = song.get()?.info;
      if (again ? history.redo || !info?.redo_turns : history.undo || !info?.undo_turns) return;
      e.preventDefault();
      e.stopPropagation();
      (again ? redo : undo)();
    };
    window.addEventListener("pointerdown", pointer, true);
    window.addEventListener("keydown", turns, true);
    window.addEventListener("keydown", keys);
    window.addEventListener("keyup", release);
    return () => {
      window.removeEventListener("pointerdown", pointer, true);
      window.removeEventListener("keydown", turns, true);
      window.removeEventListener("keydown", keys);
      window.removeEventListener("keyup", release);
    };
  }, [synth]);
}

/** Has the computer's keys play in another octave while a track is on show that wants that. */
function useOctave(octave: number | undefined) {
  useEffect(() => {
    if (octave === undefined) return;
    const before = keyboardOctave.get();
    keyboardOctave.set(octave);
    return () => keyboardOctave.set(before);
  }, [octave]);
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
  const layer = layerView();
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
      {layer && <layer.Switch />}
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
  /** What comes before them. */
  before: ReactNode;
}) {
  const { does, settings, any, clip, bar, before } = props;
  const { tool, snap, velocity } = settings;
  const none = !does.all.length;
  return (
    <div className="tools" role="toolbar" aria-label="Notes">
      {before}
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

/** What the timeline shows in place of clips, while it does. */
function useLayerOn() {
  const layer = layerView();
  return layer?.useOn() ? layer : undefined;
}

export function Studio({ onStart }: { onStart: () => Promise<void> }) {
  const { connected, presets, patch, error } = useSyncExternalStore(store.subscribe, store.get);
  const complaint = useSyncExternalStore(complaints.subscribe, complaints.get);
  const state = useSyncExternalStore(song.subscribe, song.get);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const armed = useSyncExternalStore(recording.subscribe, recording.get);
  const prefs = useSettings();
  const roomy = useWide();
  const [wanted, setView] = useState<View>("notes");
  const view = roomy && wanted === "tracks" ? "notes" : wanted;
  const other = instrumentOf(state?.track);
  /** Whether the synth's editor is on show, which has its own undo, presets and keyboard. */
  const synthView = view === "sound" && !other;
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const [several, setSeveral] = useState(false);
  const layer = useLayerOn();
  const rows = useRef<HTMLUListElement>(null);
  const shown = state?.track?.id;
  const open = state?.clip?.id;
  const opened = state?.opened;
  useEffect(() => setChosen(new Set()), [shown, open, opened]);
  useEffect(() => setPicked(new Set()), [opened]);
  useShortcuts(synthView);
  useOctave(other?.octave);
  const synth = useRef<HTMLDivElement>(null);
  if (!state) return null;
  const { info, track, clip, notes } = state;
  const { loop } = info;
  const bar = barOf(info);
  const does = view === "notes" && clip && actions(state, clip, chosen, prefs.snap, setChosen);
  const grid = prefs.grid === BAR ? bar : prefs.grid;
  const clips = clipActions(state, picked, grid, setPicked);
  const inSong = view === "song";
  const says = inSong ? describeClips(info, clips.all) : `${track?.title}: ${describe(state, chosen) || `${notes.count} note${notes.count === 1 ? "" : "s"}`}`;
  const views: [View, string][] = [
    ["song", "Song"],
    ["notes", "Notes"],
    ["sound", "Sound"],
  ];
  if (!roomy) views.unshift(["tracks", "Tracks"]);
  const roll = (before?: ReactNode) =>
    does &&
    clip && (
      <>
        <Tools does={does} settings={prefs} any={notes.count > 0} clip={clip} bar={bar} before={before} />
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
    );
  const written = (
    <>
      {clip && clip.loop > 0 ? (
        other ? (
          <other.Notes state={state} clip={clip} roll={roll} />
        ) : (
          roll()
        )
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
      {layer ? (
        <layer.Tools state={state}>
          <TempoTool info={info} />
        </layer.Tools>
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
    track && other ? (
      <other.Sound key={`${opened} ${track.id}`} track={track} />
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
          <Place name="transport" track={track} />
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
          (track && other ? (
            <other.Picker track={track} />
          ) : (
            <Presets key={`${opened} ${shown}`} presets={presets} patch={patch} connected={connected} />
          ))}
        {(roomy || view === "tracks" || view === "sound") && track && track.patch !== null && (
          <SoundBar key={`variants ${opened} ${shown}`} track={track} />
        )}
        <Place name="header" track={track} />
        {!synthView && <MidiButton />}
      </header>
      {/* The synth's editor shows its own errors. */}
      {(complaint || (error && !synthView)) && (
        <p className="toast error" role="alert">
          {complaint || error}
        </p>
      )}
      <Place name="panel" track={track} />
      <div className="rooms">
        {(roomy || view === "tracks") && <Tracks tracks={info.tracks} chosen={shown ?? 0} rows={rows} roof={roofOf(info)} />}
        {view !== "tracks" && (
          <div className="work">{view === "sound" ? sound : inSong ? arrangement : written}</div>
        )}
      </div>
      {!synthView && (
        <>
          {track && other ? <other.Keys track={track} /> : <Piano />}
          <footer>
            <span role="status">
              {armed ? "Recording. " : ""}
              {inSong && layer ? <layer.Status state={state} /> : says}
            </span>
            <span className="keys">
              {inSong ? (
                (layer?.hint ?? "Double-click to add or open a clip. Drag an end to repeat it.")
              ) : other ? (
                <other.Hint view={view} />
              ) : (
                "Play with A to K. Ctrl and wheel to zoom."
              )}
            </span>
          </footer>
        </>
      )}
      {!connected && <Start onStart={onStart} />}
    </div>
  );
}
