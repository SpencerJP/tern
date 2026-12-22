import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { type Param, type Route, beginEdit, edit, editOnce, endEdit, store } from "./connection";
import { clamp, follow } from "./drag";
import { changeRoute, colour, removeRoute } from "./routes";

type Props = { param: Param; label: string };

const SWEEP = 270;
const PIXELS_FOR_FULL_RANGE = 200;

function arc(from: number, to: number, radius = 30) {
  const point = (degrees: number) => {
    const angle = ((degrees - 225) * Math.PI) / 180;
    return `${40 + radius * Math.cos(angle)} ${40 + radius * Math.sin(angle)}`;
  };
  return `M ${point(from)} A ${radius} ${radius} 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

/** Buttons for named values, a knob for numbers. */
export function Control(props: Props) {
  return props.param.choices.length ? <Choices {...props} /> : <Knob {...props} />;
}

/**
 * Every option is on screen. A `<select>` opens its list in a separate window, which closes at once
 * inside a plugin, because focus goes back to the host.
 */
function Choices({ param, label }: Props) {
  return (
    <div className="choices" role="radiogroup" aria-label={param.name}>
      <strong>{label}</strong>
      {param.choices.map((choice, i) => (
        <button
          key={choice}
          type="button"
          role="radio"
          aria-checked={param.value === i}
          // A whole gesture, so Live records it as one automation edit.
          onClick={() => editOnce(param.id, i)}
        >
          {choice}
        </button>
      ))}
    </div>
  );
}

/** Drag up or down, or use the wheel. Shift is fine control, double-click resets. */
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

  const element = useRef<HTMLDivElement>(null);
  // React's own wheel events cannot stop the page scrolling.
  const wheel = useRef((_: WheelEvent) => {});
  wheel.current = (e: WheelEvent) => {
    e.preventDefault();
    const up = e.deltaY < 0 ? 1 : -1;
    const next = param.step
      ? clamp(param.value + up * param.step, param.min, param.max)
      : valueAt(clamp(travelOf(param.value) + up * (e.shiftKey ? 0.005 : 0.03)));
    edit(param.id, next);
  };
  useEffect(() => {
    const knob = element.current;
    const listen = (e: WheelEvent) => wheel.current(e);
    knob?.addEventListener("wheel", listen, { passive: false });
    return () => knob?.removeEventListener("wheel", listen);
  }, []);

  const [typing, setTyping] = useState(false);
  const commit = (text: string) => {
    setTyping(false);
    const value = Number.parseFloat(text);
    if (Number.isFinite(value)) editOnce(param.id, clamp(value, param.min, param.max));
  };

  const { routes } = useSyncExternalStore(store.subscribe, store.get);
  const mine = param.modulatable ? routes.filter((r) => r.dst === param.id) : [];
  const travel = travelOf(param.value);

  return (
    <div
      className="knob"
      ref={element}
      data-mod={param.modulatable ? param.id : undefined}
      role="slider"
      aria-label={param.name}
      aria-valuemin={param.min}
      aria-valuemax={param.max}
      aria-valuenow={param.value}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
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
        {mine.map((route, i) => {
          // How far this route swings the knob, from where it is.
          const reach = travel + route.amount;
          const back = route.bipolar ? travel - route.amount : travel;
          const [from, to] = [clamp(Math.min(back, reach)), clamp(Math.max(back, reach))];
          return (
            <path
              key={route.src}
              className="ring"
              style={{ stroke: colour(route.src) }}
              d={arc(from * SWEEP, Math.max(to * SWEEP, from * SWEEP + 0.1), 38 - (i % 3) * 3)}
            />
          );
        })}
      </svg>
      <strong>{label}</strong>
      {typing ? (
        <input
          className="entry"
          autoFocus
          aria-label={`value of ${param.name}`}
          defaultValue={param.value.toFixed(decimals)}
          onPointerDown={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          onBlur={(e) => commit(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            if (e.key === "Escape") setTyping(false);
          }}
        />
      ) : (
        <output
          title="Double-click to type a value"
          onDoubleClick={(e) => {
            e.stopPropagation();
            setTyping(true);
          }}
        >
          {param.value.toFixed(decimals)} {param.unit}
        </output>
      )}
      {mine.map((route) => (
        <Amount key={route.src} route={route} name={param.name} />
      ))}
    </div>
  );
}

/** A route's amount, under the knob it moves. Drag to change it, double-click to remove it. */
function Amount({ route, name }: { route: Route; name: string }) {
  return (
    <button
      type="button"
      className="amount"
      style={{ color: colour(route.src) }}
      aria-label={`${route.src} amount on ${name}`}
      title="Drag up or down. Double-click to remove."
      onDoubleClick={(e) => {
        e.stopPropagation();
        removeRoute(route);
      }}
      onPointerDown={(e) => {
        const from = route.amount;
        follow(e, (_, dy) => {
          const amount = Math.round(clamp(from - dy / 150, -1, 1) * 100) / 100;
          changeRoute(route, { amount });
        });
      }}
    >
      {route.src} {Math.round(route.amount * 100)}%
    </button>
  );
}
