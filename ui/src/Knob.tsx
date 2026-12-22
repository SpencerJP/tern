import { useRef } from "react";
import { type Param, beginEdit, edit, endEdit } from "./connection";

type Props = { param: Param; label: string };

const SWEEP = 270;
const PIXELS_FOR_FULL_RANGE = 200;

function arc(from: number, to: number) {
  const point = (degrees: number) => {
    const angle = ((degrees - 225) * Math.PI) / 180;
    return `${40 + 32 * Math.cos(angle)} ${40 + 32 * Math.sin(angle)}`;
  };
  return `M ${point(from)} A 32 32 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

/** A menu for named values, a knob for numbers. */
export function Control(props: Props) {
  return props.param.choices.length ? <Menu {...props} /> : <Knob {...props} />;
}

function Menu({ param, label }: Props) {
  return (
    <label className="menu">
      <strong>{label}</strong>
      <select
        aria-label={param.name}
        value={param.value}
        onChange={(e) => edit(param.id, Number(e.target.value))}
      >
        {param.choices.map((choice, i) => (
          <option key={choice} value={i}>
            {choice}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Drag up or down. Shift is fine control, double-click resets. */
function Knob({ param, label }: Props) {
  /** Travel runs from 0 to 1, and is kept unrounded so stepped knobs can be dragged slowly. */
  const drag = useRef<{ y: number; travel: number } | null>(null);
  const range = param.max - param.min;
  const travelOf = (value: number) => Math.pow((value - param.min) / range, param.skew);
  const valueAt = (travel: number) => {
    const value = param.min + range * Math.pow(travel, 1 / param.skew);
    return param.step ? Math.round(value / param.step) * param.step : value;
  };
  const turned = travelOf(param.value) * SWEEP;
  const decimals = param.step ? 0 : param.unit === "s" ? 3 : 1;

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
        drag.current = { y: e.clientY, travel: travelOf(param.value) };
        beginEdit(param.id);
      }}
      onPointerMove={(e) => {
        if (!drag.current) return;
        const speed = (e.shiftKey ? 0.1 : 1) / PIXELS_FOR_FULL_RANGE;
        const next = drag.current.travel + (drag.current.y - e.clientY) * speed;
        const travel = Math.min(1, Math.max(0, next));
        drag.current = { y: e.clientY, travel };
        edit(param.id, valueAt(travel));
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
      onDoubleClick={() => edit(param.id, param.default)}
    >
      <svg viewBox="0 0 80 80" aria-hidden>
        <path className="track" d={arc(0, SWEEP)} />
        <path className="fill" d={arc(0, Math.max(turned, 0.1))} />
      </svg>
      <strong>{label}</strong>
      <output>
        {param.value.toFixed(decimals)} {param.unit}
      </output>
    </div>
  );
}
