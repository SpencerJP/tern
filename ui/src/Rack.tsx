import { type PointerEvent as ReactPointerEvent, useState } from "react";
import { follow } from "./drag";
import { Controls } from "./Group";
import { Icon } from "./Icon";
import { Switch } from "./Knob";
import { arrange } from "./layout";
import { type Param, type Route, setFxOrder } from "./connection";

type Props = {
  order: readonly string[];
  params: ReadonlyMap<string, Param>;
  routes: readonly Route[];
};

const placeAt = (e: PointerEvent) => {
  const row = document.elementFromPoint(e.clientX, e.clientY)?.closest("li[data-place]");
  return row ? Number(row.getAttribute("data-place")) : undefined;
};

/** The effects in the order they run, with the controls of the chosen one beside or below it. */
export function Rack({ order, params, routes }: Props) {
  const [chosen, setChosen] = useState("");
  const [moving, setMoving] = useState<{ from: number; to: number | undefined } | null>(null);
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
    let far = false;
    follow(
      e,
      (dx, dy, now) => {
        far ||= Math.hypot(dx, dy) > 4;
        if (far) setMoving({ from, to: placeAt(now) });
      },
      (end) => {
        setMoving(null);
        const to = far && end.type !== "pointercancel" ? placeAt(end) : undefined;
        if (to !== undefined) move(from, to);
      },
    );
  };
  const state = (i: number) => {
    if (moving?.from === i) return "moving";
    return moving?.to === i ? "over" : undefined;
  };

  return (
    // The last row takes up whatever height the chosen effect needs beyond the list.
    <div className="rack" style={{ gridTemplateRows: `repeat(${order.length}, auto) 1fr` }}>
      <ol aria-label="Effects, first to last">
        {order.map((effect, i) => {
          const on = params.get(`fx.${effect}.on`);
          return (
            // On a phone the chosen effect's controls sit under its row, so the rows leave gaps.
            <li key={effect} data-place={i} className={state(i)} style={{ order: i * 2 }}>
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
                {title(effect)}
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
            {arrange(`fx.${shown}`, title(shown), params, routes).map((group) => (
              <Controls key={group.title} group={group} />
            ))}
          </div>
        </section>
      )}
    </div>
  );
}
