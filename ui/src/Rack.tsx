import { type PointerEvent as ReactPointerEvent, useRef, useState } from "react";
import { follow } from "./drag";
import { FilterView } from "./FilterView";
import { Controls } from "./Group";
import { Icon } from "./Icon";
import { Switch } from "./Knob";
import { arrange } from "./layout";
import { type Param, type Route, setFxOrder } from "./connection";

type Props = {
  order: readonly string[];
  params: ReadonlyMap<string, Param>;
  routes: readonly Route[];
  changed: ReadonlySet<string>;
};

/** An effect being dragged: where it started, where it would land and how far each row is moved. */
type Moving = { from: number; to: number; dy: number; tops: number[] };

/** The place nearest to where the dragged row now is. */
const nearest = (tops: number[], at: number) =>
  tops.reduce((best, top, i) => (Math.abs(top - at) < Math.abs((tops[best] ?? 0) - at) ? i : best), 0);

/** How far row `i` is from where it sits, while another is being dragged. */
function offset({ from, to, dy, tops }: Moving, i: number) {
  if (i === from) return dy;
  const place = i > from && i <= to ? i - 1 : i < from && i >= to ? i + 1 : i;
  return (tops[place] ?? 0) - (tops[i] ?? 0);
}

/** The effects in the order they run, with the controls of the chosen one beside or below it. */
export function Rack({ order, params, routes, changed }: Props) {
  const [chosen, setChosen] = useState("");
  const [moving, setMoving] = useState<Moving | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const isOn = (effect: string) => (params.get(`fx.${effect}.on`)?.value ?? 0) >= 0.5;
  const shown = order.includes(chosen) ? chosen : (order.find(isOn) ?? order[0]);
  // "Distortion On" names the module "Distortion".
  const title = (effect: string) => params.get(`fx.${effect}.on`)?.name.replace(/ On$/, "") ?? effect;

  const move = (from: number, to: number) => {
    if (to < 0 || to >= order.length || to === from) return;
    const next = [...order];
    next.splice(to, 0, ...next.splice(from, 1));
    setFxOrder(next);
  };
  const place = order.indexOf(shown ?? "");
  const drag = (from: number) => (e: ReactPointerEvent) => {
    const start = e.clientY + window.scrollY;
    let tops: number[] | undefined;
    let next: Moving | undefined;
    follow(
      e,
      (dx, dy, now) => {
        // A press that hardly moves is a click.
        if (!tops && Math.hypot(dx, dy) <= 4) return;
        tops ??= [...(list.current?.children ?? [])].map(
          (row) => row.getBoundingClientRect().top + window.scrollY,
        );
        const [first = 0, last = 0, own = 0] = [tops[0], tops.at(-1), tops[from]];
        const by = Math.min(last - own, Math.max(first - own, now.clientY + window.scrollY - start));
        next = { from, to: nearest(tops, own + by), dy: by, tops };
        setMoving(next);
      },
      (end) => {
        setMoving(null);
        if (next && end.type !== "pointercancel") move(from, next.to);
      },
    );
  };

  return (
    // The last row takes up whatever height the chosen effect needs beyond the list.
    <div className="rack" style={{ gridTemplateRows: `repeat(${order.length}, auto) 1fr` }}>
      <ol ref={list} aria-label="Effects, first to last" className={moving ? "sorting" : undefined}>
        {order.map((effect, i) => {
          const on = params.get(`fx.${effect}.on`);
          return (
            // On a phone the chosen effect's controls sit under its row, so the rows leave gaps.
            <li
              key={effect}
              className={moving?.from === i ? "moving" : undefined}
              style={{
                order: i * 2,
                transform: moving ? `translateY(${offset(moving, i)}px)` : undefined,
              }}
            >
              {on && <Switch param={on} label="" />}
              <button
                type="button"
                className="name"
                aria-expanded={effect === shown}
                title="Click to edit, drag to reorder"
                onClick={() => setChosen(effect)}
                onPointerDown={(e) => {
                  // A finger here scrolls the page. It reorders by the grip instead.
                  if (e.pointerType === "touch") return;
                  setChosen(effect);
                  drag(i)(e);
                }}
              >
                <span className={changed.has(`fx.${effect}`) ? "changed" : undefined}>
                  {title(effect)}
                </span>
              </button>
              <span className="grip" title="Drag to reorder" onPointerDown={drag(i)}>
                <Icon name="grip" />
              </span>
            </li>
          );
        })}
      </ol>
      {shown && (
        <section
          aria-label={title(shown)}
          className={isOn(shown) ? "module" : "module off"}
          style={{ order: place * 2 + 1 }}
        >
          <div className="head">
            <h2>{title(shown)}</h2>
            <button
              type="button"
              className="quiet"
              aria-label={`move ${title(shown)} earlier`}
              title="Move earlier"
              disabled={place <= 0}
              onClick={() => move(place, place - 1)}
            >
              <Icon name="up" />
            </button>
            <button
              type="button"
              className="quiet"
              aria-label={`move ${title(shown)} later`}
              title="Move later"
              disabled={place === order.length - 1}
              onClick={() => move(place, place + 1)}
            >
              <Icon name="down" />
            </button>
          </div>
          <div className="groups">
            {shown === "filter" && <FilterView slot="fx.filter" />}
            {arrange(`fx.${shown}`, title(shown), params, routes).map((group) => (
              <Controls key={group.title} group={group} />
            ))}
          </div>
        </section>
      )}
    </div>
  );
}
