// Keeps Live's shortcuts working while the plugin window has the keyboard.

import { tellWindow } from "./connection";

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

export function installKeyboardRouting() {
  if (!window.ipc) return;
  window.addEventListener("keydown", forward);
  window.addEventListener("keyup", forward);
  const releaseKeyboard = () => {
    if (!isTextField(document.activeElement)) tellWindow({ type: "blur" });
  };
  window.addEventListener("pointerup", releaseKeyboard);
  window.addEventListener("focusout", () => setTimeout(releaseKeyboard));
}
