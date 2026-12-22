import { useEffect, useRef, useSyncExternalStore } from "react";
import { beginEdit, edit, endEdit, store, viewTable } from "./connection";
import { clamp, follow } from "./drag";
import { useSize } from "./size";

/** How far back the last frame sits, as a part of the picture. */
const DEPTH = { x: 0.22, y: 0.36 };
const MARGIN = 12;

/** The oscillator's wavetable, one line for each frame, the one being played picked out. */
export function WaveView({ osc }: { osc: string }) {
  const { params, tables, revision, connected } = useSyncExternalStore(store.subscribe, store.get);
  const value = (name: string) => params.get(`${osc}.${name}`)?.value ?? 0;
  const [type, shape, table] = [value("type"), value("basic.shape"), value("wt.table")];
  const position = value("wt.position") / 100;
  const canvas = useRef<HTMLCanvasElement>(null);
  const { width, height } = useSize(canvas, 280, 160);
  const on = value("on");
  const frames = tables.get(osc);
  // Only an imported table can change without a parameter changing.
  const imported = type === 2 ? revision : 0;

  useEffect(() => {
    if (connected) viewTable(osc);
  }, [osc, type, shape, table, imported, connected]);

  useEffect(() => {
    const surface = canvas.current;
    const paint = surface?.getContext("2d");
    if (!surface || !paint) return;
    const scale = window.devicePixelRatio || 1;
    surface.width = Math.round(width * scale);
    surface.height = Math.round(height * scale);
    paint.setTransform(scale, 0, 0, scale, 0, 0);
    paint.lineJoin = "round";
    // The page's own colours, which change when the oscillator is switched off.
    const style = getComputedStyle(surface);
    const accent = style.color;
    if (!frames?.length) {
      paint.fillStyle = accent;
      paint.font = `${style.fontSize} ${style.fontFamily}`;
      paint.textAlign = "center";
      paint.fillText("No table loaded", width / 2, height / 2);
      return;
    }
    const last = frames.length - 1;
    // A single frame has nothing behind it.
    const [across, back] = last ? [width * DEPTH.x, height * DEPTH.y] : [0, 0];
    const swing = (height - back) / 2 - MARGIN;
    const middle = (depth: number) => height - MARGIN - swing - depth * back;
    const trace = (wave: number[], depth: number) => {
      paint.beginPath();
      wave.forEach((sample, i) => {
        const x = MARGIN + depth * across + (i / (wave.length - 1)) * (width - 2 * MARGIN - across);
        const y = middle(depth) - sample * swing;
        if (i) paint.lineTo(x, y);
        else paint.moveTo(x, y);
      });
    };
    paint.strokeStyle = accent;
    paint.fillStyle = accent;
    for (let i = last; i >= 0; i -= 1) {
      const wave = frames[i];
      if (!wave || !last) continue;
      trace(wave, i / last);
      // Frames further back fade away.
      paint.globalAlpha = 0.5 - 0.35 * (i / last);
      paint.stroke();
    }
    const at = last ? position * last : 0;
    const [low, high] = [frames[Math.floor(at)], frames[Math.ceil(at)]];
    if (low && high) {
      const mix = at - Math.floor(at);
      const now = low.map((v, i) => v + ((high[i] ?? v) - v) * mix);
      const depth = last ? position : 0;
      trace(now, depth);
      paint.globalAlpha = 1;
      paint.lineWidth = 2.5;
      paint.shadowColor = accent;
      paint.shadowBlur = 12;
      paint.stroke();
      paint.shadowBlur = 0;
      paint.lineTo(width - MARGIN - (1 - depth) * across, middle(depth));
      paint.lineTo(MARGIN + depth * across, middle(depth));
      paint.globalAlpha = 0.14;
      paint.fill();
    }
  }, [frames, position, width, height, on]);

  const id = `${osc}.wt.position`;
  return (
    <canvas
      ref={canvas}
      className={type === 0 ? "wave" : "wave movable"}
      role="img"
      aria-label={`wavetable of ${osc}`}
      title={type === 0 ? "" : "Drag up or down to move through the table"}
      onPointerDown={(e) => {
        if (type === 0) return;
        const from = position;
        beginEdit(id);
        follow(
          e,
          (_, dy) => edit(id, clamp(from - dy / 100) * 100),
          () => endEdit(id),
        );
      }}
    />
  );
}
