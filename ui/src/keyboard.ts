// In the plugin window, keeps Live's shortcuts working. In a browser, plays notes.

import { noteOff, noteOn, tellWindow } from "./connection";

function isTextField(element: Element | null) {
  return element instanceof HTMLInputElement && element.type !== "range";
}

function forward(event: KeyboardEvent) {
  if (isTextField(document.activeElement)) return;
  event.preventDefault();
  if (event.repeat) return;
  // `keyCode` is deprecated, but it is exactly the Windows key code the host needs.
  tellWindow({ type: "key", code: event.keyCode, down: event.type === "keydown" });
}

/** The octave at the left end of the keys on screen. The computer keyboard plays one above it. */
let octave = 3;
const listeners = new Set<() => void>();

export const keyboardOctave = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => octave,
  set(next: number) {
    const within = Math.min(7, Math.max(0, next));
    if (within === octave) return;
    octave = within;
    for (const listener of listeners) listener();
  },
};

/** The layout Live uses: A is C, the row above holds the black keys, Z and X change octave. */
const KEYS = "KeyA KeyW KeyS KeyE KeyD KeyF KeyT KeyG KeyY KeyH KeyU KeyJ KeyK".split(" ");

function playFromKeys() {
  /** The note each key started, so it ends correctly after an octave change. */
  const held = new Map<string, number>();

  window.addEventListener("keydown", (event) => {
    if (event.repeat || event.ctrlKey || event.altKey || event.metaKey) return;
    if (isTextField(document.activeElement)) return;
    if (event.code === "KeyZ") keyboardOctave.set(octave - 1);
    if (event.code === "KeyX") keyboardOctave.set(octave + 1);
    const step = KEYS.indexOf(event.code);
    if (step < 0 || held.has(event.code)) return;
    const note = 12 * (octave + 2) + step;
    held.set(event.code, note);
    noteOn(note, 0.8);
  });
  const release = (code: string) => {
    const note = held.get(code);
    if (note === undefined) return;
    held.delete(code);
    noteOff(note);
  };
  window.addEventListener("keyup", (event) => release(event.code));
  // Keys let go while the page is in the background are never reported.
  window.addEventListener("blur", () => [...held.keys()].forEach(release));
}

export function installKeyboardRouting() {
  if (!window.ipc) {
    playFromKeys();
    return;
  }
  window.addEventListener("keydown", forward);
  window.addEventListener("keyup", forward);
  const releaseKeyboard = () => {
    if (!isTextField(document.activeElement)) tellWindow({ type: "blur" });
  };
  window.addEventListener("pointerup", releaseKeyboard);
  window.addEventListener("focusout", () => setTimeout(releaseKeyboard));
}
