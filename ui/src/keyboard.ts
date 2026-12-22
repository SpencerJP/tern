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

/** The layout Live uses: A is C, the row above holds the black keys, Z and X change octave. */
const KEYS = "KeyA KeyW KeyS KeyE KeyD KeyF KeyT KeyG KeyY KeyH KeyU KeyJ KeyK".split(" ");

function playFromKeys() {
  let octave = 4;
  /** The note each key started, so it ends correctly after an octave change. */
  const held = new Map<string, number>();

  window.addEventListener("keydown", (event) => {
    if (event.repeat || event.ctrlKey || event.altKey || event.metaKey) return;
    if (isTextField(document.activeElement)) return;
    if (event.code === "KeyZ") octave = Math.max(0, octave - 1);
    if (event.code === "KeyX") octave = Math.min(8, octave + 1);
    const step = KEYS.indexOf(event.code);
    if (step < 0 || held.has(event.code)) return;
    const note = 12 * (octave + 1) + step;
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
