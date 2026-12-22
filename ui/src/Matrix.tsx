import { useState } from "react";
import { type Param, type Route, setRoutes } from "./connection";

type Props = { routes: readonly Route[]; sources: readonly string[]; params: Param[] };

type Picking = { row: number; field: "src" | "dst" | "via" };

/** Which row and column each choice sits under: "osc1.level" is in the group "osc1". */
function groups(params: Param[]) {
  const found = new Map<string, Param[]>();
  for (const param of params) {
    if (!param.modulatable) continue;
    // "fx.delay.time" is in the group "fx.delay".
    const parts = param.id.split(".");
    const slot = parts.slice(0, parts[0] === "fx" ? 2 : 1).join(".");
    found.set(slot, [...(found.get(slot) ?? []), param]);
  }
  return [...found];
}

/** The modulation routes. Its pickers are buttons, as native lists do not work in a plugin. */
export function Matrix({ routes, sources, params }: Props) {
  const [picking, setPicking] = useState<Picking | null>(null);
  const names = new Map(params.map((p) => [p.id, p.name]));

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
      aria-label={`${field} of route ${row + 1}`}
      aria-expanded={picking?.row === row && picking.field === field}
      onClick={() =>
        setPicking(picking?.row === row && picking.field === field ? null : { row, field })
      }
    >
      {label}
    </button>
  );

  return (
    <section className="matrix" aria-label="Modulation matrix">
      <h2>Matrix</h2>
      {routes.length === 0 && <p>No routes yet. A route lets one source move one control.</p>}
      {routes.map((route, row) => (
        <div key={row} className="route">
          {button(row, "src", route.src)}
          <span aria-hidden>→</span>
          {button(row, "dst", names.get(route.dst) ?? route.dst)}
          <input
            type="range"
            aria-label={`amount of route ${row + 1}`}
            min={-100}
            max={100}
            value={Math.round(route.amount * 100)}
            onChange={(e) => change(row, { amount: Number(e.target.value) / 100 })}
            onDoubleClick={() => change(row, { amount: 0 })}
          />
          <output>{Math.round(route.amount * 100)} %</output>
          <button
            type="button"
            aria-pressed={route.bipolar}
            onClick={() => change(row, { bipolar: !route.bipolar })}
          >
            Both ways
          </button>
          <span>via</span>
          {button(row, "via", route.via ?? "none")}
          <button
            type="button"
            aria-label={`remove route ${row + 1}`}
            onClick={() => {
              setPicking(null);
              setRoutes(routes.filter((_, i) => i !== row));
            }}
          >
            ×
          </button>
          {picking?.row === row && (
            <div className="picker">
              {picking.field === "dst" ? (
                groups(params).map(([slot, members]) => (
                  <div key={slot}>
                    <strong>{slot}</strong>
                    {members.map((param) => (
                      <button key={param.id} type="button" onClick={() => pick(param.id)}>
                        {param.id.slice(slot.length + 1)}
                      </button>
                    ))}
                  </div>
                ))
              ) : (
                <div>
                  {picking.field === "via" && (
                    <button type="button" onClick={() => pick(null)}>
                      none
                    </button>
                  )}
                  {sources.map((source) => (
                    <button key={source} type="button" onClick={() => pick(source)}>
                      {source}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      ))}
      <button
        type="button"
        className="add"
        disabled={routes.length >= 64}
        onClick={() => {
          const pair = free();
          if (pair) setRoutes([...routes, { ...pair, amount: 0.25, bipolar: false, via: null }]);
        }}
      >
        Add route
      </button>
    </section>
  );
}
