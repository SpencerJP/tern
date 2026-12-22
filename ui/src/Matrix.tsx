import { type CSSProperties, useState } from "react";
import { type Param, type Route, setRoutes } from "./connection";
import { Icon } from "./Icon";
import { title } from "./layout";
import { colour } from "./routes";

type Props = { routes: readonly Route[]; sources: readonly string[]; params: Param[] };

/** `slot` is the module whose controls are on show, while choosing where a route goes. */
type Picking = { row: number; field: "src" | "dst" | "via"; slot: string };

/** "osc1.level" belongs to "osc1", and "fx.delay.time" to "fx.delay". */
const slotOf = (id: string) => id.split(".").slice(0, id.startsWith("fx.") ? 2 : 1).join(".");

/** Which row and column each choice sits under: "osc1.level" is in the group "osc1". */
function groups(params: Param[]) {
  const found = new Map<string, Param[]>();
  for (const param of params) {
    if (!param.modulatable) continue;
    const slot = slotOf(param.id);
    found.set(slot, [...(found.get(slot) ?? []), param]);
  }
  return [...found];
}

/** The modulation routes. Its pickers are buttons, as native lists do not work in a plugin. */
export function Matrix({ routes, sources, params }: Props) {
  const [picking, setPicking] = useState<Picking | null>(null);
  const names = new Map(params.map((p) => [p.id, p.name]));

  /** An effect takes its name from its switch, "Delay On". */
  const module = (slot: string) => names.get(`${slot}.on`)?.replace(/ On$/, "") ?? title(slot);

  const taken = (src: string, dst: string, except?: number) =>
    routes.some((r, i) => i !== except && r.src === src && r.dst === dst);
  /** A new route goes on a pair nothing uses yet. */
  const free = () => {
    const moved = params.filter((p) => p.modulatable).map((p) => p.id);
    for (const dst of ["osc1.wt.position", ...moved]) {
      if (!taken("lfo1", dst)) return { src: "lfo1", dst };
    }
    return undefined;
  };

  // A source moves a control through one route only, so a choice that would double up is ignored.
  const change = (row: number, part: Partial<Route>) =>
    setRoutes(
      routes.map((route, i) => {
        const next = { ...route, ...part };
        return i === row && !taken(next.src, next.dst, row) ? next : route;
      }),
    );

  const pick = (value: string | null) => {
    if (!picking) return;
    change(picking.row, { [picking.field]: value } as Partial<Route>);
    setPicking(null);
  };

  const button = (row: number, field: Picking["field"], label: string) => (
    <button
      type="button"
      className="pick"
      aria-label={`${field} of route ${row + 1}`}
      aria-expanded={picking?.row === row && picking.field === field}
      onClick={() =>
        setPicking(
          picking?.row === row && picking.field === field
            ? null
            : { row, field, slot: slotOf(routes[row]?.dst ?? "") },
        )
      }
    >
      {label}
    </button>
  );

  const choice = (key: string, text: string, now: boolean, choose: () => void) => (
    <button key={key} type="button" aria-pressed={now} onClick={choose}>
      {text}
    </button>
  );

  return (
    <section className="module matrix" aria-label="Modulation matrix">
      <div className="head">
        <h2>Routes</h2>
        <button
          type="button"
          className="solid"
          disabled={routes.length >= 64}
          onClick={() => {
            const pair = free();
            if (pair) setRoutes([...routes, { ...pair, amount: 0.25, bipolar: false, via: null }]);
          }}
        >
          <Icon name="add" />
          Add route
        </button>
      </div>
      {routes.length === 0 && <p>A route lets one source move one control. Add one here, or drag a source onto a knob.</p>}
      {routes.map((route, row) => (
        <div key={row} className="route" style={{ "--accent": colour(route.src) } as CSSProperties}>
          {button(row, "src", title(route.src))}
          <Icon name="to" />
          {button(row, "dst", names.get(route.dst) ?? route.dst)}
          <input
            type="range"
            aria-label={`amount of route ${row + 1}`}
            min={-100}
            max={100}
            value={Math.round(route.amount * 100)}
            style={{ "--at": `${50 + route.amount * 50}%` } as CSSProperties}
            onChange={(e) => change(row, { amount: Number(e.target.value) / 100 })}
            onDoubleClick={() => change(row, { amount: 0 })}
          />
          <output>{Math.round(route.amount * 100)} %</output>
          <button
            type="button"
            className="both"
            title="Move the control down as well as up"
            aria-pressed={route.bipolar}
            onClick={() => change(row, { bipolar: !route.bipolar })}
          >
            Both ways
          </button>
          <span className="via">
            via {button(row, "via", route.via ? title(route.via) : "None")}
          </span>
          <button
            type="button"
            className="quiet remove"
            title="Remove"
            aria-label={`remove route ${row + 1}`}
            onClick={() => {
              setPicking(null);
              setRoutes(routes.filter((_, i) => i !== row));
            }}
          >
            <Icon name="remove" />
          </button>
          {picking?.row === row && (
            <div className="picker">
              {picking.field === "dst" ? (
                <>
                  <div className="pills">
                    {groups(params).map(([slot]) =>
                      choice(slot, module(slot), slot === picking.slot, () => setPicking({ ...picking, slot })),
                    )}
                  </div>
                  <div className="pills">
                    {groups(params)
                      .find(([slot]) => slot === picking.slot)?.[1]
                      .map((param) =>
                        choice(
                          param.id,
                          param.name.slice(module(picking.slot).length + 1),
                          param.id === route.dst,
                          () => pick(param.id),
                        ),
                      )}
                  </div>
                </>
              ) : (
                <div className="pills">
                  {picking.field === "via" && choice("none", "None", !route.via, () => pick(null))}
                  {sources.map((source) =>
                    choice(source, title(source), source === route[picking.field], () => pick(source)),
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      ))}
    </section>
  );
}
