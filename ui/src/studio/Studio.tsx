import { useEffect, useState, useSyncExternalStore } from "react";
import { store } from "../connection";
import { Icon } from "../Icon";
import { MidiButton } from "../MidiButton";
import { Presets } from "../Presets";
import { toggle, transport } from "./player";
import { attempt, describe, Roll } from "./Roll";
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
      if (e.target instanceof HTMLInputElement || !store.get().connected) return;
      const command = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (command && key === "z") (e.shiftKey ? redo : undo)();
      else if (command && key === "y") redo();
      else if (key === " " && !(tabbed && e.target instanceof HTMLButtonElement)) {
        if (!e.repeat) toggle();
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

export function Studio({ onStart }: { onStart: () => Promise<void> }) {
  const { connected, presets, patch, error } = useSyncExternalStore(store.subscribe, store.get);
  const state = useSyncExternalStore(song.subscribe, song.get);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  useShortcuts();
  if (!state) return null;
  const { info, notes } = state;
  const clip = info.tracks[0]?.clips[0];
  const { loop } = info;
  const says = describe(state, chosen);
  const remove = () => {
    if (!clip) return;
    // An undo can take away a note that is still chosen.
    const ids = [...chosen].filter((id) => notes.find(id) >= 0);
    if (ids.length) attempt({ type: "notes.remove", clip: clip.id, ids });
    setChosen(new Set());
  };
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
              <path d={playing ? "M6 6h12v12H6z" : "M7 4v16l13-8z"} />
            </svg>
          </button>
          <Tempo bpm={info.bpm} />
          {loop && (
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={loop.on}
              onClick={() => attempt({ type: "loop", ...loop, on: !loop.on })}
            >
              Loop
            </button>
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
      {clip && clip.loop > 0 ? (
        <div className="desk">
          <Roll state={state} clip={clip} chosen={chosen} onChoose={setChosen} />
          {!notes.count && (
            <p className="hint">Tap or click the grid to add a note. Drag its end to make it longer.</p>
          )}
        </div>
      ) : (
        <p>This version cannot show what is in this song.</p>
      )}
      <footer>
        <span role="status">{says || `${notes.count} note${notes.count === 1 ? "" : "s"}`}</span>
        <button type="button" className="quiet" disabled={!says} onClick={remove}>
          <Icon name="remove" />
          Delete
        </button>
      </footer>
      {!connected && <Start onStart={onStart} />}
    </main>
  );
}
