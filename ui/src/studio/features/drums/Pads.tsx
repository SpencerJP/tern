// The pads to play, where a synth track has its keyboard.

import {
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { noteOff, noteOn } from "../../../connection";
import { choosePad, padHue, usePad } from "./drums";
import type { Pad } from "../../generated/song";
import { byNote } from "../../song";

/** Each finger holds its own pad. */
function useStrikes() {
  const fingers = useRef(new Map<number, number>());
  const [down, setDown] = useState<ReadonlySet<number>>(new Set());
  const show = () => setDown(new Set(fingers.current.values()));
  const lift = (pointer: number) => {
    const note = fingers.current.get(pointer);
    if (note === undefined) return;
    fingers.current.delete(pointer);
    noteOff(note);
    show();
  };
  const strike = (pointer: number, note: number, velocity: number) => {
    lift(pointer);
    fingers.current.set(pointer, note);
    noteOn(note, velocity);
    choosePad(note);
    show();
  };
  const liftAll = () => [...fingers.current.keys()].forEach(lift);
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
  return { down, strike, lift };
}

export function Pads({ pads }: { pads: readonly Pad[] }) {
  const [open, setOpen] = useState(() => window.matchMedia("(min-width: 720px) and (min-height: 700px)").matches);
  const [full, setFull] = useState(false);
  const chosen = usePad(pads);
  const { down, strike, lift } = useStrikes();
  const whole = useRef<HTMLDivElement>(null);

  // Over the whole page, and without the browser's bars where it allows that. An iPhone does not.
  useEffect(() => {
    if (!full) return;
    const element = whole.current!;
    let filled = false;
    const changed = () => {
      if (document.fullscreenElement === element) filled = true;
      else if (filled) setFull(false);
    };
    const escape = (e: globalThis.KeyboardEvent) => e.key === "Escape" && setFull(false);
    document.addEventListener("fullscreenchange", changed);
    window.addEventListener("keydown", escape);
    element.requestFullscreen?.({ navigationUI: "hide" }).catch(() => {});
    return () => {
      document.removeEventListener("fullscreenchange", changed);
      window.removeEventListener("keydown", escape);
      if (document.fullscreenElement === element) document.exitFullscreen().catch(() => {});
    };
  }, [full]);

  const press = (e: PointerEvent<HTMLButtonElement>, note: number) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    // Lower down on it is louder, as on the keyboard.
    const box = e.currentTarget.getBoundingClientRect();
    strike(e.pointerId, note, 0.35 + Math.min(1, Math.max(0, (e.clientY - box.top) / box.height)) * 0.65);
  };
  // Not `onClick`: a second finger would be struck twice (see touch.ts).
  const key = (e: KeyboardEvent, note: number, on: boolean) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    if (on) {
      e.preventDefault();
      if (!e.repeat) strike(-note, note, 0.8);
    } else lift(-note);
  };

  return (
    <div className={`padroom${open ? " open" : ""}${full ? " full" : ""}`} ref={whole}>
      <div className="piano-bar">
        {!full && (
          <button type="button" className="quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Hide pads" : "Show pads"}
          </button>
        )}
        {(open || full) && (
          <button type="button" className="quiet expand" onClick={() => setFull(!full)}>
            {full ? "Exit full screen" : "Full screen"}
          </button>
        )}
      </div>
      {(open || full) && (
        <div className="pads" onContextMenu={(e) => e.preventDefault()}>
          {byNote(pads).map((pad, i) => (
            <button
              key={pad.note}
              type="button"
              className={down.has(pad.note) ? "lit" : undefined}
              style={{ "--hue": padHue(pad) } as CSSProperties}
              aria-current={pad.note === chosen?.note}
              onPointerDown={(e) => press(e, pad.note)}
              onPointerUp={(e) => lift(e.pointerId)}
              onPointerCancel={(e) => lift(e.pointerId)}
              onLostPointerCapture={(e) => lift(e.pointerId)}
              onKeyDown={(e) => key(e, pad.note, true)}
              onKeyUp={(e) => key(e, pad.note, false)}
            >
              {pad.name || `Pad ${i + 1}`}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
