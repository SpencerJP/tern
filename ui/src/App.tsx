import { useState, useSyncExternalStore } from "react";
import { Control } from "./Knob";
import { Matrix } from "./Matrix";
import { Rack } from "./Rack";
import { type Param, plugin, rename, setNaming, store, tellWindow } from "./connection";

/** Each tab shows the module slots whose names start with one of these. */
const TABS = [
  { name: "Osc", slots: ["osc", "sub", "noise", "master"] },
  { name: "Filter", slots: ["filter"] },
  { name: "Env", slots: ["env"] },
  { name: "LFO", slots: ["lfo"] },
  { name: "Matrix", slots: ["macro"] },
  { name: "FX", slots: [] },
];

export function App() {
  const { connected, params, patch, error, routes, sources, fxOrder } = useSyncExternalStore(
    store.subscribe,
    store.get,
  );
  const [tab, setTab] = useState("Osc");
  // Slots no tab names go on the first one, so a new module is never hidden.
  const tabOf = (slot: string) =>
    TABS.find((t) => t.slots.includes(slot.replace(/\d+$/, "")))?.name ?? "Osc";
  // One panel per module slot: "osc1.level" belongs to "osc1", titled "Osc 1".
  const panels = new Map<string, Param[]>();
  for (const param of params.values()) {
    const slot = param.id.split(".")[0] ?? "";
    // The rack lays out the effects itself.
    if (slot === "test" || slot === "fx") continue;
    panels.set(slot, [...(panels.get(slot) ?? []), param]);
  }

  return (
    <main>
      <header>
        <h1>{plugin.product}</h1>
        <input
          aria-label="Patch name"
          value={patch}
          maxLength={64}
          disabled={!connected}
          onFocus={() => setNaming(true)}
          onBlur={() => setNaming(false)}
          onChange={(e) => rename(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        />
        <span className={connected ? "status on" : "status"} role="status">
          {connected ? "Connected" : "Not connected"}
        </span>
      </header>
      <nav aria-label="Pages">
        {TABS.map(({ name }) => (
          <button key={name} type="button" aria-pressed={tab === name} onClick={() => setTab(name)}>
            {name}
          </button>
        ))}
      </nav>
      {error && <p className="error">{error}</p>}
      <div className="panels">
        {[...panels].filter(([slot]) => tabOf(slot) === tab).map(([slot, members]) => {
          const title = slot.replace(/^lfo/, "LFO").replace(/^./, (c) => c.toUpperCase()).replace(/(\d+)$/, " $1");
          return (
            <section key={slot} aria-label={title}>
              <h2>{title}</h2>
              {members.map((param) => (
                <Control key={param.id} param={param} label={param.name.slice(title.length + 1)} />
              ))}
            </section>
          );
        })}
        {tab === "FX" && <Rack order={fxOrder} params={params} />}
        {tab === "Matrix" && (
          <Matrix routes={routes} sources={sources} params={[...params.values()]} />
        )}
      </div>
      <footer>
        <span>
          {plugin.branch} {plugin.commit}
        </span>
        {window.ipc ? (
          <span>
            Window size
            <button onClick={() => tellWindow({ type: "resize", width: 900, height: 560 })}>
              Normal
            </button>
            <button onClick={() => tellWindow({ type: "resize", width: 1200, height: 750 })}>
              Large
            </button>
          </span>
        ) : (
          <span>Play with A to K, black keys above. Z and X change octave.</span>
        )}
      </footer>
    </main>
  );
}
