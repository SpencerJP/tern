import { useSyncExternalStore } from "react";
import { Knob } from "./Knob";
import { plugin, rename, setNaming, store, tellWindow } from "./connection";

export function App() {
  const { connected, params, patch, error } = useSyncExternalStore(store.subscribe, store.get);
  const visible = [...params.values()].filter((p) => !p.id.startsWith("test."));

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
      <section aria-label="Master">
        {visible.map((param) => (
          <Knob key={param.id} param={param} />
        ))}
      </section>
      <footer>
        <span>
          {plugin.branch} {plugin.commit}
        </span>
        <span>
          Window size
          <button onClick={() => tellWindow({ type: "resize", width: 900, height: 560 })}>
            Normal
          </button>
          <button onClick={() => tellWindow({ type: "resize", width: 1200, height: 750 })}>
            Large
          </button>
        </span>
      </footer>
    </main>
  );
}
