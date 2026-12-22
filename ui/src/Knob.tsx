import { useRef } from "react";
import { type Param, beginEdit, edit, endEdit } from "./connection";

const SWEEP = 270;
const PIXELS_FOR_FULL_RANGE = 200;

function arc(from: number, to: number) {
  const point = (degrees: number) => {
    const angle = ((degrees - 225) * Math.PI) / 180;
    return `${40 + 32 * Math.cos(angle)} ${40 + 32 * Math.sin(angle)}`;
  };
  return `M ${point(from)} A 32 32 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

/** Drag up or down. Shift is fine control, double-click resets. */
export function Knob({ param }: { param: Param }) {
  const drag = useRef<{ y: number; value: number } | null>(null);
  const range = param.max - param.min;
  const turned = ((param.value - param.min) / range) * SWEEP;

  const finish = () => {
    if (!drag.current) return;
    drag.current = null;
    endEdit(param.id);
  };

  return (
    <div
      className="knob"
      role="slider"
      aria-label={param.name}
      aria-valuemin={param.min}
      aria-valuemax={param.max}
      aria-valuenow={param.value}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { y: e.clientY, value: param.value };
        beginEdit(param.id);
      }}
      onPointerMove={(e) => {
        if (!drag.current) return;
        const speed = (e.shiftKey ? 0.1 : 1) * (range / PIXELS_FOR_FULL_RANGE);
        const next = drag.current.value + (drag.current.y - e.clientY) * speed;
        const value = Math.min(param.max, Math.max(param.min, next));
        drag.current = { y: e.clientY, value };
        edit(param.id, value);
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
      onDoubleClick={() => edit(param.id, param.default)}
    >
      <svg viewBox="0 0 80 80" aria-hidden>
        <path className="track" d={arc(0, SWEEP)} />
        <path className="fill" d={arc(0, Math.max(turned, 0.1))} />
      </svg>
      <strong>{param.name}</strong>
      <output>
        {param.value.toFixed(1)} {param.unit}
      </output>
    </div>
  );
}
