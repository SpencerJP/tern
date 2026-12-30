import {
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { noteOff, noteOn } from "./connection";
import { keyboardOctave } from "./keyboard";
import { arrange, type Key, noteName, outline, type Row, rollOn } from "./pianoRoll";
import { useSize } from "./size";

/** The key under a pointer. Lower down on it is louder. */
const under = (e: ReactPointerEvent) => {
  const key = document.elementFromPoint(e.clientX, e.clientY)?.closest("[data-note]");
  if (!key) return null;
  const box = key.getBoundingClientRect();
  const depth = Math.min(1, Math.max(0, (e.clientY - box.top) / box.height));
  return { note: Number(key.getAttribute("data-note")), velocity: 0.35 + depth * 0.65 };
};

/** The key a pointer is on, counted from the left, and the note it started there. */
type Finger = { place: number; note: number; velocity: number } | null;

/** What each pointer is on, or null while it is between keys. */
function useFingers(from: number) {
  const fingers = useRef(new Map<number, Finger>());
  const [down, setDown] = useState<ReadonlySet<number>>(new Set());
  const held = () => [...fingers.current.values()].filter((f) => f !== null);
  const sounding = () => new Set(held().map((f) => f.note));
  const on = (key: ReturnType<typeof under>): Finger => key && { place: key.note - from, ...key };

  /** Changes what the pointers are on, and plays the difference. */
  const change = (edit: (map: Map<number, Finger>) => void) => {
    const before = sounding();
    edit(fingers.current);
    const after = sounding();
    for (const note of before) if (!after.has(note)) noteOff(note);
    for (const f of held()) if (!before.has(f.note) && after.delete(f.note)) noteOn(f.note, f.velocity);
    setDown(new Set(held().map((f) => f.place)));
  };
  const lift = (pointer: number) => change((map) => map.delete(pointer));
  const liftAll = () => change((map) => map.clear());

  // A page that is put away never hears the finger leave.
  useEffect(() => {
    window.addEventListener("blur", liftAll);
    document.addEventListener("visibilitychange", liftAll);
    return () => {
      window.removeEventListener("blur", liftAll);
      document.removeEventListener("visibilitychange", liftAll);
      liftAll();
    };
  }, []);

  return {
    down,
    handlers: {
      onPointerDown(e: ReactPointerEvent) {
        const key = under(e);
        if (!key || e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        change((map) => map.set(e.pointerId, on(key)));
      },
      // Sliding along the keys plays each one.
      onPointerMove(e: ReactPointerEvent) {
        if (!fingers.current.has(e.pointerId)) return;
        // By key and not by note, so a held key keeps its note when the octave changes.
        const finger = on(under(e));
        if (fingers.current.get(e.pointerId)?.place !== finger?.place) {
          change((map) => map.set(e.pointerId, finger));
        }
      },
      onPointerUp: (e: ReactPointerEvent) => lift(e.pointerId),
      onPointerCancel: (e: ReactPointerEvent) => lift(e.pointerId),
      onLostPointerCapture: (e: ReactPointerEvent) => lift(e.pointerId),
    },
  };
}

/** A button the shape the key is seen to have, so that a finger finds the key it appears to be on. */
function shapeOf(row: Row, key: Key) {
  const points = outline(row, key);
  const across = points.map((p) => p[0]);
  const along = points.map((p) => p[1]);
  const left = Math.min(...across);
  const top = Math.min(...along);
  const width = Math.max(...across) - left;
  const height = Math.max(...along) - top;
  const corners = points.map(([x, y]) => `${x - left}px ${y - top}px`);
  return { left, top, width, height, clipPath: `polygon(${corners.join(", ")})` };
}

function Keys({ octave, full }: { octave: number; full: boolean }) {
  const bed = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const roll = useRef<ReturnType<typeof rollOn>>(null);
  const { width, height } = useSize(bed, 800, 160);
  const { down, handlers } = useFingers(12 * (octave + 1));
  useEffect(() => {
    roll.current = rollOn(canvas.current!, keyboardOctave.get());
    return () => roll.current?.stop();
  }, []);
  useEffect(() => roll.current?.resize(width, height, full), [width, height, full]);
  useEffect(() => roll.current?.go(octave), [octave]);
  // Where the keys end up. While they slide there, a finger already finds them in their new places.
  const rows = arrange(width, height, octave, full);
  return (
    <div className="bed" ref={bed} {...handlers} onContextMenu={(e) => e.preventDefault()}>
      <canvas ref={canvas} aria-hidden="true" />
      <div className="touch">
        {rows.flatMap((row) => row.keys.map((key) => (
          <button
            key={key.note}
            type="button"
            tabIndex={-1}
            data-note={key.note}
            aria-label={noteName(key.note)}
            aria-pressed={down.has(key.note - 12 * (octave + 1))}
            className={key.black ? "black" : "white"}
            style={shapeOf(row, key)}
          />
        )))}
      </div>
    </div>
  );
}

/** A keyboard to play on screen. Open from the start where there is likely no other, unless the page
 * around it says when it is. */
export function Piano(props: { open?: boolean; onOpen?: (open: boolean) => void }) {
  const [mine, setMine] = useState(() => window.matchMedia("(pointer: coarse)").matches);
  const { open = mine, onOpen: setOpen = setMine } = props;
  const [full, setFull] = useState(false);
  const piano = useRef<HTMLDivElement>(null);
  const octave = useSyncExternalStore(keyboardOctave.subscribe, keyboardOctave.get);

  // Over the whole page, and without the browser's bars where it allows that. An iPhone does not.
  useEffect(() => {
    if (!full) return;
    const element = piano.current!;
    let whole = false;
    const changed = () => {
      if (document.fullscreenElement === element) whole = true;
      else if (whole) setFull(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFull(false);
    };
    document.addEventListener("fullscreenchange", changed);
    window.addEventListener("keydown", escape);
    const overflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    element.requestFullscreen?.({ navigationUI: "hide" }).catch(() => {});
    return () => {
      document.removeEventListener("fullscreenchange", changed);
      window.removeEventListener("keydown", escape);
      document.body.style.overflow = overflow;
      if (document.fullscreenElement === element) document.exitFullscreen().catch(() => {});
    };
  }, [full]);

  return (
    <div className={`piano${open ? " open" : ""}${full ? " full" : ""}`} ref={piano}>
      <div className="piano-bar">
        {!full && (
          <button type="button" className="quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Hide keys" : "Show keys"}
          </button>
        )}
        {open && (
          <>
            <button
              type="button"
              className="quiet"
              aria-label="octave down"
              disabled={octave <= 0}
              onClick={() => keyboardOctave.set(octave - 1)}
            >
              −
            </button>
            <span>Octave {octave}</span>
            <button
              type="button"
              className="quiet"
              aria-label="octave up"
              disabled={octave >= 7}
              onClick={() => keyboardOctave.set(octave + 1)}
            >
              +
            </button>
            <button type="button" className="quiet expand" onClick={() => setFull(!full)}>
              {full ? "Exit full screen" : "Full screen"}
            </button>
          </>
        )}
      </div>
      {open && <Keys octave={octave} full={full} />}
    </div>
  );
}
