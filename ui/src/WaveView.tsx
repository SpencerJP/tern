import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { beginEdit, edit, endEdit, live, store, viewTable } from "./connection";
import { clamp, follow } from "./drag";
import { useSize } from "./size";
import { WaveEditor } from "./WaveEditor";

/** How far back the last frame sits, as a part of the picture, and how much smaller it looks. */
const DEPTH = { x: 0.3, y: 0.46, shrink: 0.3 };
const MARGIN = 12;

/** The oscillator's wavetable, one line for each frame, the one being played picked out. */
export function WaveView({ osc }: { osc: string }) {
  const { params, tables, revision, connected } = useSyncExternalStore(store.subscribe, store.get);
  const value = (name: string) => params.get(`${osc}.${name}`)?.value ?? 0;
  const [type, shape, table] = [value("type"), value("basic.shape"), value("wt.table")];
  const position = value("wt.position") / 100;
  // While a note sounds, the picked out frame follows modulation.
  const moved = useSyncExternalStore(live.subscribe, () => live.get(`${osc}.wt.position`));
  const shown = moved === undefined ? position : clamp(moved / 100);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [editing, setEditing] = useState(false);
  const { width, height } = useSize(canvas, 280, 160);
  const on = value("on");
  const frames = tables.get(osc);
  // Only an imported table can change without a parameter changing.
  const imported = type === 2 ? revision : 0;

  useEffect(() => {
    if (connected) viewTable(osc);
  }, [osc, type, shape, table, imported, connected]);

  // The frames behind stay put while modulation moves, so they are drawn once, on their own.
  const behind = useMemo(() => document.createElement("canvas"), []);
  const drawn = useRef("");
  const serial = useRef(0);
  const stamp = useMemo(() => (serial.current += 1), [frames, width, height, on]);

  useEffect(() => {
    const surface = canvas.current;
    const paint = surface?.getContext("2d");
    if (!surface || !paint) return;
    const scale = window.devicePixelRatio || 1;
    const [wide, tall] = [Math.round(width * scale), Math.round(height * scale)];
    if (surface.width !== wide || surface.height !== tall) {
      surface.width = wide;
      surface.height = tall;
    }
    paint.setTransform(scale, 0, 0, scale, 0, 0);
    paint.clearRect(0, 0, width, height);
    paint.globalAlpha = 1;
    paint.lineWidth = 1;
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
    const swing = Math.max(0, (height - back) / 2 - MARGIN);
    const middle = (depth: number) => height - MARGIN - swing - depth * back;
    // Frames further back are smaller, as if seen from in front of and above the first one.
    const size = (depth: number) => (last ? 1 - DEPTH.shrink * depth : 1);
    const full = width - 2 * MARGIN - across;
    const left = (depth: number) => MARGIN + depth * across;
    const trace = (paint: CanvasRenderingContext2D, wave: number[], depth: number) => {
      paint.beginPath();
      wave.forEach((sample, i) => {
        const x = left(depth) + (i / (wave.length - 1)) * full * size(depth);
        const y = middle(depth) - sample * swing * size(depth);
        if (i) paint.lineTo(x, y);
        else paint.moveTo(x, y);
      });
    };
    const backdrop = (paint: CanvasRenderingContext2D) => {
      paint.setTransform(scale, 0, 0, scale, 0, 0);
      paint.lineJoin = "round";
      paint.strokeStyle = accent;
      paint.fillStyle = accent;
      for (let i = last; i >= 0; i -= 1) {
        const wave = frames[i];
        if (!wave || !last) continue;
        const depth = i / last;
        trace(paint, wave, depth);
        // Frames further back fade away.
        paint.globalAlpha = 0.65 - 0.45 * depth;
        paint.stroke();
        // Each one hides a little of those behind it, which is what reads as depth.
        paint.lineTo(left(depth) + full * size(depth), middle(depth) + swing * size(depth));
        paint.lineTo(left(depth), middle(depth) + swing * size(depth));
        paint.fillStyle = style.backgroundColor;
        paint.globalAlpha = 0.35;
        paint.fill();
        paint.fillStyle = accent;
      }
    };
    const key = `${stamp} ${accent} ${scale}`;
    const layer = behind.getContext("2d");
    if (layer && drawn.current !== key) {
      drawn.current = key;
      behind.width = wide;
      behind.height = tall;
      backdrop(layer);
    }
    paint.drawImage(behind, 0, 0, width, height);
    paint.strokeStyle = accent;
    paint.fillStyle = accent;
    const at = last ? shown * last : 0;
    const [low, high] = [frames[Math.floor(at)], frames[Math.ceil(at)]];
    if (low && high) {
      const mix = at - Math.floor(at);
      const now = low.map((v, i) => v + ((high[i] ?? v) - v) * mix);
      const depth = last ? shown : 0;
      trace(paint, now, depth);
      paint.globalAlpha = 1;
      paint.lineWidth = 2.5;
      paint.shadowColor = accent;
      paint.shadowBlur = 12;
      paint.stroke();
      paint.shadowBlur = 0;
      paint.lineTo(left(depth) + full * size(depth), middle(depth));
      paint.lineTo(left(depth), middle(depth));
      paint.globalAlpha = 0.14;
      paint.fill();
    }
  }, [frames, shown, width, height, on]);

  const id = `${osc}.wt.position`;
  return (
    <div className="waveview">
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

      <button type="button" className="edit" onClick={() => setEditing(true)}>
        Edit
      </button>
      {editing && <WaveEditor osc={osc} close={() => setEditing(false)} />}
    </div>
  );
}
