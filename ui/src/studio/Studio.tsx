import { useEffect, useState, useSyncExternalStore } from "react";
import { store } from "../connection";
import { Icon } from "../Icon";
import { MidiButton } from "../MidiButton";
import { Piano } from "../Piano";
import { Presets } from "../Presets";
import { type Actions, actions, attempt } from "./actions";
import { toggle, transport } from "./player";
import { record, recording } from "./record";
import { describe, Roll } from "./Roll";
import { SNAPS, type Settings, set, useSettings } from "./settings";
import { redo, song, undo } from "./song";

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

function Tempo({ bpm }: { bpm: number }) {
  const [typed, setTyped] = useState<string | null>(null);
  const set = (to: number) => {
    setTyped(null);
    if (Number.isFinite(to) && to > 0 && to !== bpm) attempt({ type: "tempo", bpm: to });
  };
  const shown = String(Math.round(bpm * 100) / 100);
  return (
    <label className="tempo">
      <input
        aria-label="Tempo in beats a minute"
        inputMode="decimal"
        value={typed ?? shown}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={() => typed !== null && set(Number.parseFloat(typed))}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") setTyped(null);
          else if (e.key === "ArrowUp") set(bpm + 1);
          else if (e.key === "ArrowDown") set(bpm - 1);
          else return;
          e.preventDefault();
        }}
      />
      BPM
    </label>
  );
}

/** Space plays and Ctrl Z undoes, wherever the focus is but in a field. */
function useShortcuts() {
  useEffect(() => {
    // Space on a button reached with Tab presses it. One that was clicked does not keep the key.
    let tabbed = false;
    const pointer = () => (tabbed = false);
    const keys = (e: KeyboardEvent) => {
      if (e.key === "Tab") tabbed = true;
      const field = e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement;
      if (field || !store.get().connected) return;
      const command = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (command && key === "z") (e.shiftKey ? redo : undo)();
      else if (command && key === "y") redo();
      else if (key === " " && !(tabbed && e.target instanceof HTMLButtonElement)) {
        if (!e.repeat) toggle();
      } else if (key === "r" && !command && !e.altKey && !e.repeat) record();
      else if (key === "l" && !command && !e.altKey) {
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
  }, []);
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
  velocity: "M5 20v-7M10 20V6M15 20v-9M20 20V4",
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

function Tools({ does, settings, any }: { does: Actions; settings: Settings; any: boolean }) {
  const { tool, snap, velocity } = settings;
  const none = !does.all.length;
  return (
    <div className="tools" role="toolbar" aria-label="Notes">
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
      <select
        aria-label="Snap notes to"
        value={snap}
        onChange={(e) => {
          set({ snap: Number(e.target.value) });
          // Letters would go on choosing from it instead of playing notes.
          e.target.blur();
        }}
      >
        {SNAPS.map(([name, ticks]) => (
          <option key={ticks} value={ticks}>
            {name}
          </option>
        ))}
      </select>
      <Press
        shape="quantise"
        word="Quantise"
        says={none ? "Quantise every note" : "Quantise the chosen notes"}
        hotkey="Q"
        disabled={!any}
        onClick={does.quantise}
      />
      <button
        type="button"
        className="quiet"
        aria-label="Delete"
        title="Delete (Del)"
        disabled={none}
        onClick={() => does.remove()}
      >
        <Icon name="remove" />
      </button>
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
  const { connected, presets, patch, error } = useSyncExternalStore(store.subscribe, store.get);
  const state = useSyncExternalStore(song.subscribe, song.get);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const armed = useSyncExternalStore(recording.subscribe, recording.get);
  const settings = useSettings();
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  useShortcuts();
  if (!state) return null;
  const { info, notes } = state;
  const clip = info.tracks[0]?.clips[0];
  const { loop } = info;
  const says = describe(state, chosen);
  const does = clip && actions(state, clip, chosen, settings.snap, setChosen);
  return (
    <main className="studio">
      <header>
        <h1>
          <Icon name="tern" />
          <span>Tern Studio</span>
        </h1>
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
          <Tempo bpm={info.bpm} />
          <Press
            shape="metronome"
            says="Metronome"
            hotkey="M"
            on={settings.metronome}
            onClick={() => set({ metronome: !settings.metronome })}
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
        </div>
        <Presets presets={presets} patch={patch} connected={connected} />
        <MidiButton />
      </header>
      {error && (
        <p className="toast error" role="alert">
          {error}
        </p>
      )}
      {does && clip.loop > 0 ? (
        <>
          <Tools does={does} settings={settings} any={notes.count > 0} />
          <div className="desk">
            <Roll
              state={state}
              clip={clip}
              chosen={chosen}
              onChoose={setChosen}
              does={does}
              settings={settings}
            />
            {!notes.count && !armed && (
              <p className="hint">
                Tap or click the grid to add a note, or press Record and play some.
              </p>
            )}
          </div>
        </>
      ) : (
        <p>This version cannot show what is in this song.</p>
      )}
      <Piano />
      <footer>
        <span role="status">
          {armed ? "Recording. " : ""}
          {says || `${notes.count} note${notes.count === 1 ? "" : "s"}`}
        </span>
        <span className="keys">Play with A to K. Ctrl and wheel to zoom.</span>
      </footer>
      {!connected && <Start onStart={onStart} />}
    </main>
  );
}
