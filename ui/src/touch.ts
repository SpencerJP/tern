// A browser only makes a click for the first finger on the screen, so while a key is held no
// button would answer a second one. This makes those clicks.

/** A finger that travels further than this is scrolling, not tapping. */
const MOVED = 10;

const control = (at: EventTarget | null) =>
  at instanceof Element ? at.closest<HTMLElement>("button, input, label, summary, a") : null;

export function installSecondFingerTaps() {
  const taps = new Map<number, { target: HTMLElement; x: number; y: number }>();

  const down = (e: PointerEvent) => {
    if (e.pointerType !== "touch" || e.isPrimary) return;
    const target = control(e.target);
    if (target) taps.set(e.pointerId, { target, x: e.clientX, y: e.clientY });
  };
  const up = (e: PointerEvent) => {
    const tap = taps.get(e.pointerId);
    taps.delete(e.pointerId);
    if (!tap || Math.hypot(e.clientX - tap.x, e.clientY - tap.y) > MOVED) return;
    if (control(document.elementFromPoint(e.clientX, e.clientY)) !== tap.target) return;
    // In case this browser does click for a second finger: then there is nothing to add.
    let clicked = false;
    const seen = () => (clicked = true);
    tap.target.addEventListener("click", seen, { once: true });
    setTimeout(() => {
      tap.target.removeEventListener("click", seen);
      if (clicked) return;
      tap.target.focus();
      tap.target.click();
    });
  };

  window.addEventListener("pointerdown", down, true);
  window.addEventListener("pointerup", up, true);
  window.addEventListener("pointercancel", (e) => taps.delete(e.pointerId), true);
}
