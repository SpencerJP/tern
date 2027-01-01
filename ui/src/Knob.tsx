import { useContext, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { type Param, type Route, store } from "./connection";
import { clamp, follow } from "./drag";
import { Glyph } from "./Icon";
import { Dial } from "./Dial";
import { Hands } from "./hands";
import { help } from "./help";
import { title } from "./layout";
import { changeRoute, colour, removeRoute } from "./routes";
import { STILL, useTip } from "./Tip";

type Props = { param: Param; label: string };

const SWEEP = 270;
/** A wheel still scrolling the page is not turning whichever knob slides under it. */
const AFTER_SCROLL = 300;
/** Notches closer together than this are one edit. */
const WHEEL_PAUSE = 400;
/** Rings and amounts shown on one knob. The rest are on the Matrix page. */
const SHOWN = 3;

let scrolled = 0;
window.addEventListener("scroll", () => (scrolled = performance.now()), true);
const PIXELS_FOR_FULL_RANGE = 200;

function arc(from: number, to: number, radius = 28) {
  const point = (degrees: number) => {
    const angle = ((degrees - 225) * Math.PI) / 180;
    return `${40 + radius * Math.cos(angle)} ${40 + radius * Math.sin(angle)}`;
  };
  return `M ${point(from)} A ${radius} ${radius} 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

/** A switch for off and on, buttons for other named values, a knob for numbers. */
export function Control(props: Props) {
  const { choices } = props.param;
  if (choices.join() === "Off,On") return <Switch {...props} />;
  return choices.length ? <Choices {...props} /> : <Knob {...props} />;
}

export function Switch({ param, label }: Props) {
  const { editOnce } = useContext(Hands);
  const on = param.value >= 0.5;
  const { ask: _, ...tip } = useTip({ title: param.name, text: help(param.id) });
  return (
    <button
      {...tip}
      aria-description={help(param.id)}
      type="button"
      role="switch"
      className="switch"
      aria-label={param.name}
      aria-checked={on}
      // A whole gesture, so Live records it as one automation edit.
      onClick={() => editOnce(param.id, on ? 0 : 1)}
    >
      {label}
    </button>
  );
}

/**
 * Every option is on screen. A `<select>` opens its list in a separate window, which closes at once
 * inside a plugin, because focus goes back to the host.
 */
function Choices({ param, label }: Props) {
  const { editOnce } = useContext(Hands);
  const { ask: _, ...tip } = useTip({ title: param.name, text: help(param.id) });
  return (
    <div
      {...tip}
      className="choices"
      role="radiogroup"
      aria-label={param.name}
      aria-description={help(param.id)}
    >
      {label && <strong>{label}</strong>}
      <div className="pills">
        {param.choices.map((choice, i) => (
          <button
            key={choice}
            type="button"
            role="radio"
            aria-checked={param.value === i}
            onClick={() => editOnce(param.id, i)}
          >
            <Glyph choice={choice} />
            {choice}
          </button>
        ))}
      </div>
    </div>
  );
}

/** Drag up or down, or use the wheel. Shift is fine control, double-click resets. */
function Knob({ param, label }: Props) {
  const { beginEdit, edit, endEdit, editOnce, live } = useContext(Hands);
  /** Travel runs from 0 to 1, and is kept unrounded so stepped knobs can be dragged slowly. */
  const drag = useRef<{ y: number; travel: number; still: number | null } | null>(null);
  const range = param.max - param.min;
  const travelOf = (value: number) => Math.pow((value - param.min) / range, param.skew);
  const valueAt = (travel: number) => {
    const value = param.min + range * Math.pow(travel, 1 / param.skew);
    return param.step ? Math.round(value / param.step) * param.step : value;
  };
  // While a note sounds, the dial follows modulation. The number stays what was set.
  const moved = useSyncExternalStore(live.subscribe, () => live.get(param.id));
  const turned = travelOf(moved ?? param.value) * SWEEP;
  const set = travelOf(param.value) * SWEEP;
  // A control with a middle, such as Pan, fills from there.
  const rest = param.min === -param.max ? SWEEP / 2 : 0;
  const whole = param.step || (param.unit === "Hz" && param.value >= 100);
  const decimals = whole ? 0 : param.unit === "s" ? 3 : 1;

  const finish = () => {
    if (!drag.current) return;
    drag.current = null;
    endEdit(param.id);
  };

  const { routes } = useSyncExternalStore(store.subscribe, store.get);
  const mine = routes
    .map((route, index) => ({ route, index }))
    .filter(({ route }) => param.modulatable && route.dst === param.id);
  const movers = mine.length
    ? ` ${mine.map(({ route }) => title(route.src)).join(" and ")} moves it (coloured ring).`
    : "";
  const what = help(param.id);
  const { ask, ...tip } = useTip(
    {
      title: param.name,
      text: what && what + movers,
      how: {
        mouse: "Drag up or down, or scroll. Shift is finer. Double click resets; click the number to type.",
        touch: "Drag the dial up or down. Double tap resets; tap the number to type.",
      },
    },
    finish,
  );

  const element = useRef<HTMLDivElement>(null);
  const turning = useRef<number | undefined>(undefined);
  const settle = () => {
    if (turning.current === undefined) return;
    clearTimeout(turning.current);
    turning.current = undefined;
    endEdit(param.id);
  };
  // React's own wheel events cannot stop the page scrolling.
  const wheel = useRef((_: WheelEvent) => {});
  wheel.current = (e: WheelEvent) => {
    if (performance.now() - scrolled < AFTER_SCROLL) return;
    e.preventDefault();
    if (turning.current === undefined) beginEdit(param.id);
    clearTimeout(turning.current);
    turning.current = window.setTimeout(settle, WHEEL_PAUSE);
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
    return () => {
      knob?.removeEventListener("wheel", listen);
      settle();
    };
  }, []);

  const [typing, setTyping] = useState(false);
  const commit = (text: string) => {
    setTyping(false);
    const value = Number.parseFloat(text);
    if (Number.isFinite(value)) editOnce(param.id, clamp(value, param.min, param.max));
  };

  const travel = travelOf(param.value);

  return (
    <div
      className="knob"
      {...tip}
      ref={element}
      data-param={param.id}
      aria-description={what}
      data-mod={param.modulatable ? param.id : undefined}
      role="slider"
      aria-label={param.name}
      aria-valuemin={param.min}
      aria-valuemax={param.max}
      aria-valuenow={param.value}
      onPointerDownCapture={(e) => {
        if (!(e.target as Element).closest(".amount, output, input")) tip.onPointerDownCapture(e);
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        // A finger on the label scrolls the page. Only the dial turns.
        if (e.pointerType === "touch" && !(e.target as Element).closest(".dial")) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        // A finger must move a little first, or holding it to ask would turn the knob.
        const still = e.pointerType === "touch" ? e.clientY : null;
        drag.current = { y: e.clientY, travel: travelOf(param.value), still };
        beginEdit(param.id);
      }}
      onPointerMove={(e) => {
        if (!drag.current) return;
        const { still } = drag.current;
        if (still !== null) {
          if (Math.abs(e.clientY - still) <= STILL) return;
          drag.current = { y: e.clientY, travel: drag.current.travel, still: null };
          return;
        }
        const speed = (e.shiftKey ? 0.1 : 1) / PIXELS_FOR_FULL_RANGE;
        const next = drag.current.travel + (drag.current.y - e.clientY) * speed;
        const travel = Math.min(1, Math.max(0, next));
        drag.current = { y: e.clientY, travel, still: null };
        edit(param.id, valueAt(travel));
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
      onDoubleClick={() => editOnce(param.id, param.default)}
    >
      <span className="dial" aria-hidden>
        <Dial
          id={param.id}
          travel={turned / SWEEP}
          value={moved ?? param.value}
          min={param.min}
          max={param.max}
          rest={rest / SWEEP}
        />
        <svg viewBox="0 0 80 80">
        {moved !== undefined && (
          // Where the knob is set, which is what dragging changes.
          <path className="set" d="M 40 17 V 10" transform={`rotate(${set - SWEEP / 2} 40 40)`} />
        )}
        {mine.slice(0, SHOWN).map(({ route, index }, i) => {
          // How far this route swings the knob, from where it is.
          const reach = travel + route.amount;
          const back = route.bipolar ? travel - route.amount : travel;
          const [from, to] = [clamp(Math.min(back, reach)), clamp(Math.max(back, reach))];
          return (
            <path
              key={index}
              className="ring"
              style={{ stroke: colour(route.src) }}
              d={arc(from * SWEEP, Math.max(to * SWEEP, from * SWEEP + 0.1), 38 - i * 3.5)}
            />
          );
        })}
        </svg>
      </span>
      <strong
        // A tap on the name is the quickest way to ask what a knob does.
        onPointerUp={(e) => e.pointerType === "touch" && ask(e.currentTarget)}
      >
        {label}
      </strong>
      {typing ? (
        <input
          className="entry"
          autoFocus
          // Typing replaces the old value rather than adding to it.
          onFocus={(e) => e.currentTarget.select()}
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
          // Or the knob captures the pointer, and takes the double-click as a reset.
          onPointerDown={(e) => e.stopPropagation()}
          // A tap is enough on a touch screen.
          onPointerUp={(e) => e.pointerType === "touch" && setTyping(true)}
          onDoubleClick={(e) => {
            e.stopPropagation();
            setTyping(true);
          }}
        >
          {param.value.toFixed(decimals)} {param.unit}
        </output>
      )}
      {mine.slice(0, SHOWN).map(({ route, index }) => (
        <Amount key={index} index={index} route={route} name={param.name} />
      ))}
      {mine.length > SHOWN && <small>+{mine.length - SHOWN} in Matrix</small>}
    </div>
  );
}

/** A route's amount, under the knob it moves. Drag to change it, double-click to remove it. */
function Amount({ index, route, name }: { index: number; route: Route; name: string }) {
  return (
    <button
      type="button"
      className="amount"
      style={{ color: colour(route.src) }}
      aria-label={`${route.src} amount on ${name}`}
      title="Drag up or down. Double click to remove."
      onDoubleClick={(e) => {
        e.stopPropagation();
        removeRoute(index);
      }}
      onPointerDown={(e) => {
        const from = route.amount;
        follow(e, (_, dy) => {
          const amount = Math.round(clamp(from - dy / 150, -1, 1) * 100) / 100;
          changeRoute(index, { amount });
        });
      }}
    >
      {title(route.src)} {Math.round(route.amount * 100)}%
    </button>
  );
}
