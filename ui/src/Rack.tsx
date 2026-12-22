import { useState } from "react";
import { Control } from "./Knob";
import { type Param, beginEdit, edit, endEdit, setFxOrder } from "./connection";

type Props = { order: readonly string[]; params: ReadonlyMap<string, Param> };

/** The effects in the order they run, beside the controls of the chosen one. */
export function Rack({ order, params }: Props) {
  const [chosen, setChosen] = useState("");
  const isOn = (effect: string) => (params.get(`fx.${effect}.on`)?.value ?? 0) >= 0.5;
  const shown = order.includes(chosen) ? chosen : (order.find(isOn) ?? order[0]);
  // "Distortion On" names the module "Distortion".
  const title = (effect: string) => params.get(`fx.${effect}.on`)?.name.replace(/ On$/, "") ?? effect;

  const move = (from: number, by: number) => {
    const next = [...order];
    next.splice(from + by, 0, ...next.splice(from, 1));
    setFxOrder(next);
  };
  const toggle = (effect: string) => {
    const id = `fx.${effect}.on`;
    beginEdit(id);
    edit(id, isOn(effect) ? 0 : 1);
    endEdit(id);
  };
  const controls = [...params.values()].filter(
    (p) => p.id.startsWith(`fx.${shown}.`) && !p.id.endsWith(".on"),
  );

  return (
    <div className="rack">
      <ol aria-label="Effects, first to last">
        {order.map((effect, i) => (
          <li key={effect}>
            <button
              type="button"
              className="power"
              aria-label={`${title(effect)} on`}
              aria-pressed={isOn(effect)}
              onClick={() => toggle(effect)}
            />
            <button
              type="button"
              className="name"
              aria-expanded={effect === shown}
              onClick={() => setChosen(effect)}
            >
              {title(effect)}
            </button>
            <button
              type="button"
              aria-label={`move ${title(effect)} earlier`}
              disabled={i === 0}
              onClick={() => move(i, -1)}
            >
              ▲
            </button>
            <button
              type="button"
              aria-label={`move ${title(effect)} later`}
              disabled={i === order.length - 1}
              onClick={() => move(i, 1)}
            >
              ▼
            </button>
          </li>
        ))}
      </ol>
      {shown && (
        <section aria-label={title(shown)}>
          <h2>{title(shown)}</h2>
          {controls.map((param) => (
            <Control key={param.id} param={param} label={param.name.slice(title(shown).length + 1)} />
          ))}
        </section>
      )}
    </div>
  );
}
