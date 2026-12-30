// The canvas a knob is drawn on. It is drawn when something changes, and keeps moving only while
// the knob is pointed at or held, or while a note sounds.

import { useEffect, useLayoutEffect, useRef } from "react";
import { playing } from "./connection";
import { BOX, type Look, drawDial } from "./dialArt";

type Props = Omit<Look, "accent" | "grab" | "clock" | "spin">;

const still = window.matchMedia("(prefers-reduced-motion: reduce)");
/** Phones and weak machines do not move every face for every note: only the one being touched. */
const weak =
  (window.matchMedia("(pointer: coarse)").matches && Math.min(screen.width, screen.height) < 600) ||
  navigator.hardwareConcurrency <= 4 ||
  ((navigator as { deviceMemory?: number }).deviceMemory ?? 8) < 4;
/** A face moving on its own needs no more than this, and the plugin shares the machine. */
const FRAME_MS = 1000 / 30;

export function Dial(props: Props) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const look = useRef(props);
  look.current = props;
  const redraw = useRef(() => {});
  /** What the canvas last showed. */
  const shown = useRef("");

  useEffect(() => {
    const element = canvas.current!;
    const dial = element.parentElement!;
    const context = element.getContext("2d")!;
    let [held, hovered] = [false, false];
    let [grab, clock, spin, last, frame] = [0, 0, 0, 0, 0];

    const alive = () => !still.matches && (held || hovered || (!weak && playing.get().length > 0));
    const colour = () => getComputedStyle(element).getPropertyValue("--accent").trim();
    const key = () => `${look.current.id} ${look.current.travel} ${look.current.value} ${colour()}`;
    const draw = () => {
      const pixels = Math.round(element.clientWidth * window.devicePixelRatio);
      // Nothing to draw on while the knob is hidden.
      if (!pixels) return;
      if (element.width !== pixels) element.width = element.height = pixels;
      const unit = pixels / BOX;
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.clearRect(0, 0, pixels, pixels);
      context.setTransform(unit, 0, 0, unit, pixels / 2, pixels / 2);
      drawDial(context, { ...look.current, accent: colour(), grab, clock, spin });
      shown.current = key();
    };
    const step = (now: number) => {
      frame = 0;
      const goal = held ? 1 : 0;
      if (last && now - last < FRAME_MS - 2 && grab === goal) {
        frame = requestAnimationFrame(step);
        return;
      }
      const passed = last ? Math.min(0.1, (now - last) / 1000) : 0;
      grab += (goal - grab) * Math.min(1, passed * 14 || 0.3);
      if (Math.abs(goal - grab) < 0.01) grab = goal;
      if (alive()) {
        clock += passed;
        spin += passed * (1 + look.current.travel * 14);
      }
      draw();
      last = alive() || grab !== goal ? now : 0;
      if (last) frame = requestAnimationFrame(step);
    };
    const wake = () => {
      frame ||= requestAnimationFrame(step);
    };
    redraw.current = () => {
      if (!frame && key() !== shown.current) draw();
    };

    const enter = (e: PointerEvent) => {
      if (e.pointerType !== "mouse") return;
      hovered = true;
      wake();
    };
    const leave = () => {
      hovered = false;
    };
    const press = () => {
      held = true;
      wake();
    };
    const release = () => {
      if (!held) return;
      held = false;
      wake();
    };
    dial.addEventListener("pointerenter", enter);
    dial.addEventListener("pointerleave", leave);
    dial.addEventListener("pointerdown", press);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    const unsubscribe = playing.subscribe(() => playing.get().length && wake());
    const observer = new ResizeObserver(draw);
    observer.observe(element);
    if (alive()) wake();

    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      unsubscribe();
      dial.removeEventListener("pointerenter", enter);
      dial.removeEventListener("pointerleave", leave);
      dial.removeEventListener("pointerdown", press);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
    };
  }, []);

  // After every render: a section switching on changes the colour and nothing else here.
  useLayoutEffect(() => redraw.current());

  return <canvas ref={canvas} />;
}
