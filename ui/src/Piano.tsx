import { type PointerEvent as ReactPointerEvent, useEffect, useRef, useState } from "react";
import { noteOff, noteOn } from "./connection";
import { useSize } from "./size";

const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const isBlack = (note: number) => NAMES[note % 12]?.endsWith("#") ?? false;

const under = (e: ReactPointerEvent) => {
  const key = document.elementFromPoint(e.clientX, e.clientY)?.closest("[data-note]");
  return key ? Number(key.getAttribute("data-note")) : null;
};

/** The key a pointer is on, counted from the left, and the note it started there. */
type Finger = { place: number; note: number } | null;

/** What each pointer is on, or null while it is between keys. */
function useFingers(from: number) {
  const fingers = useRef(new Map<number, Finger>());
  const [down, setDown] = useState<ReadonlySet<number>>(new Set());
  const held = () => [...fingers.current.values()].filter((f) => f !== null);
  const sounding = () => new Set(held().map((f) => f.note));
  const on = (note: number | null): Finger => (note === null ? null : { place: note - from, note });

  /** Changes what the pointers are on, and plays the difference. */
  const change = (edit: (map: Map<number, Finger>) => void) => {
    const before = sounding();
    edit(fingers.current);
    const after = sounding();
    for (const note of before) if (!after.has(note)) noteOff(note);
    for (const note of after) if (!before.has(note)) noteOn(note, 0.8);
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
        const note = under(e);
        if (note === null || e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        change((map) => map.set(e.pointerId, on(note)));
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

function Keys({ from }: { from: number }) {
  const bed = useRef<HTMLDivElement>(null);
  const { width } = useSize(bed, 800, 100);
  const { down, handlers } = useFingers(from);
  // Two octaves where the keys stay wide enough for a finger, and the C that closes them.
  const notes = Array.from({ length: (width >= 560 ? 24 : 12) + 1 }, (_, i) => from + i);
  const whites = notes.filter((n) => !isBlack(n)).length;
  let white = 0;
  return (
    <div className="bed" ref={bed} {...handlers} onContextMenu={(e) => e.preventDefault()}>
      {notes.map((note) => {
        const black = isBlack(note);
        const place = black ? { left: `${(white / whites) * 100}%`, width: `${62 / whites}%` } : {};
        if (!black) white += 1;
        const name = `${NAMES[note % 12]}${Math.floor(note / 12) - 1}`;
        return (
          <button
            key={note}
            type="button"
            tabIndex={-1}
            data-note={note}
            aria-label={name}
            aria-pressed={down.has(note - from)}
            className={black ? "black" : "white"}
            style={place}
          >
            {note % 12 === 0 && <span>{name}</span>}
          </button>
        );
      })}
    </div>
  );
}

/** A keyboard to play on screen. Open from the start where there is likely no other. */
export function Piano() {
  const [open, setOpen] = useState(() => window.matchMedia("(pointer: coarse)").matches);
  const [octave, setOctave] = useState(3);
  return (
    <div className={open ? "piano open" : "piano"}>
      <div className="piano-bar">
        <button type="button" className="quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Hide keys" : "Show keys"}
        </button>
        {open && (
          <>
            <button
              type="button"
              className="quiet"
              aria-label="octave down"
              disabled={octave <= 0}
              onClick={() => setOctave(octave - 1)}
            >
              −
            </button>
            <span>Octave {octave}</span>
            <button
              type="button"
              className="quiet"
              aria-label="octave up"
              disabled={octave >= 7}
              onClick={() => setOctave(octave + 1)}
            >
              +
            </button>
          </>
        )}
      </div>
      {open && <Keys from={12 * (octave + 1)} />}
    </div>
  );
}
