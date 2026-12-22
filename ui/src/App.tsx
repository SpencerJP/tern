import { useSyncExternalStore } from "react";
import { Control } from "./Knob";
import { type Param, plugin, rename, setNaming, store, tellWindow } from "./connection";

export function App() {
  const { connected, params, patch, error } = useSyncExternalStore(store.subscribe, store.get);
  // One panel per module slot: "osc1.level" belongs to "osc1", titled "Osc 1".
  const panels = new Map<string, Param[]>();
  for (const param of params.values()) {
    const slot = param.id.split(".")[0] ?? "";
    if (slot === "test") continue;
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
      {error && <p className="error">{error}</p>}
      <div className="panels">
        {[...panels].map(([slot, members]) => {
          const title = slot.replace(/^./, (c) => c.toUpperCase()).replace(/(\d+)$/, " $1");
          return (
            <section key={slot} aria-label={title}>
              <h2>{title}</h2>
              {members.map((param) => (
                <Control key={param.id} param={param} label={param.name.slice(title.length + 1)} />
              ))}
            </section>
          );
        })}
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
