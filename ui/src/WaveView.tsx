import { useEffect, useRef, useSyncExternalStore } from "react";
import { beginEdit, edit, endEdit, store, viewTable } from "./connection";
import { clamp, follow } from "./drag";

const WIDTH = 190;
const HEIGHT = 120;
/** How far back the last frame sits. */
const DEPTH = { x: 46, y: 52 };

/** The oscillator's wavetable, one line for each frame, the one being played picked out. */
export function WaveView({ osc }: { osc: string }) {
  const { params, tables, revision, connected } = useSyncExternalStore(store.subscribe, store.get);
  const value = (name: string) => params.get(`${osc}.${name}`)?.value ?? 0;
  const [type, shape, table] = [value("type"), value("basic.shape"), value("wt.table")];
  const position = value("wt.position") / 100;
  const canvas = useRef<HTMLCanvasElement>(null);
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
    surface.width = WIDTH * scale;
    surface.height = HEIGHT * scale;
    paint.setTransform(scale, 0, 0, scale, 0, 0);
    paint.clearRect(0, 0, WIDTH, HEIGHT);
    if (!frames?.length) {
      paint.fillStyle = "#969dab";
      paint.fillText("No table loaded", 50, HEIGHT / 2);
      return;
    }
    const line = (wave: number[], depth: number, style: string, width: number) => {
      paint.beginPath();
      wave.forEach((sample, i) => {
        const x = 6 + depth * DEPTH.x + (i / (wave.length - 1)) * (WIDTH - 12 - DEPTH.x);
        const y = HEIGHT - 28 - depth * DEPTH.y - sample * 24;
        if (i) paint.lineTo(x, y);
        else paint.moveTo(x, y);
      });
      paint.strokeStyle = style;
      paint.lineWidth = width;
      paint.stroke();
    };
    const last = frames.length - 1;
    for (let i = last; i >= 0; i -= 1) {
      const wave = frames[i];
      if (wave && last) line(wave, i / last, "#454c5c", 1);
    }
    const at = last ? position * last : 0;
    const [low, high] = [frames[Math.floor(at)], frames[Math.ceil(at)]];
    if (low && high) {
      const mix = at - Math.floor(at);
      const now = low.map((v, i) => v + ((high[i] ?? v) - v) * mix);
      line(now, last ? position : 0.5, "#ffb454", 2);
    }
  }, [frames, position]);

  const id = `${osc}.wt.position`;
  return (
    <canvas
      ref={canvas}
      className="wave"
      style={{ width: WIDTH, height: HEIGHT }}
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
