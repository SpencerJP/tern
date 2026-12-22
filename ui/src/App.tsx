import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { EnvEditor } from "./EnvEditor";
import { Control } from "./Knob";
import { LfoEditor } from "./LfoEditor";
import { Presets } from "./Presets";
import { Sources } from "./Sources";
import { WaveView } from "./WaveView";
import { Matrix } from "./Matrix";
import { Rack } from "./Rack";
import { type Param, plugin, redo, rename, setNaming, store, tellWindow, undo } from "./connection";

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
  const snapshot = useSyncExternalStore(store.subscribe, store.get);
  const { connected, params, patch, error, routes, sources, fxOrder, lfos, history, presets } =
    snapshot;
  const [browsing, setBrowsing] = useState(false);
  const closePresets = useCallback(() => setBrowsing(false), []);
  /** The oscillator page's panel, the envelope and the LFO on show. */
  const [chosen, setChosen] = useState({ osc: "osc1", env: "env1", lfo: "lfo1" });
  // In the plugin window these keys belong to Live.
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if (window.ipc || !(e.ctrlKey || e.metaKey) || e.target instanceof HTMLInputElement) return;
      const key = e.key.toLowerCase();
      if (key === "z") (e.shiftKey ? redo : undo)();
      else if (key === "y") redo();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, []);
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

  const open = (source: string) => {
    if (source.startsWith("env")) {
      setChosen({ ...chosen, env: source });
      setTab("Env");
    } else if (source.startsWith("lfo")) {
      setChosen({ ...chosen, lfo: source });
      setTab("LFO");
    } else {
      setTab("Matrix");
    }
  };
  const title = (slot: string) =>
    slot.replace(/^lfo/, "LFO").replace(/^./, (c) => c.toUpperCase()).replace(/(\d+)$/, " $1");
  const isOff = (slot: string) => params.get(`${slot}.on`)?.value === 0;
  const panel = (slot: string, members: Param[]) => (
    <section key={slot} aria-label={title(slot)} className={isOff(slot) ? "off" : undefined}>
      <h2>{title(slot)}</h2>
      {/^osc\d$/.test(slot) && <WaveView osc={slot} />}
      {members.map((param) => (
        <Control key={param.id} param={param} label={param.name.slice(title(slot).length + 1)} />
      ))}
    </section>
  );
  // Pages with several of a thing show one at a time.
  const picked = ({ Osc: "osc", Env: "env", LFO: "lfo" } as const)[tab as "Osc" | "Env" | "LFO"];
  const shown = picked ? chosen[picked] : "";
  const choose = picked && (
    <div className="slots">
      {[...panels.keys()]
        .filter((slot) => tabOf(slot) === tab)
        .sort((a, b) => Number(a === "master") - Number(b === "master"))
        .map((slot) => (
          <button
            key={slot}
            type="button"
            aria-pressed={slot === shown}
            onClick={() => setChosen({ ...chosen, [picked]: slot })}
          >
            {title(slot)}
          </button>
        ))}
    </div>
  );
  const editors = picked === "env" || picked === "lfo" ? picked : null;

  return (
    <main>
      <div className="top">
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
        <Presets
          presets={presets}
          patch={patch}
          open={browsing}
          show={() => setBrowsing(true)}
          close={closePresets}
        />
        <button type="button" disabled={!history.undo} onClick={undo}>
          Undo
        </button>
        <button type="button" disabled={!history.redo} onClick={redo}>
          Redo
        </button>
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
      <Sources sources={sources} onOpen={open} />
      </div>
      {error && <p className="error">{error}</p>}
      <div className="panels">
        {editors && (
          <section className="slot" aria-label={title(shown)}>
            {choose}
            {editors === "env" ? (
              <EnvEditor slot={shown} params={params} />
            ) : (
              <LfoEditor key={shown} slot={shown} params={params} drawn={lfos.get(shown)} />
            )}
            {panels.get(shown)?.map((param) => (
              <Control key={param.id} param={param} label={param.name.slice(title(shown).length + 1)} />
            ))}
          </section>
        )}
        {picked === "osc" && choose}
        {picked === "osc" && panel(shown, panels.get(shown) ?? [])}
        {!picked &&
          [...panels]
            .filter(([slot]) => tabOf(slot) === tab)
            .map(([slot, members]) => panel(slot, members))}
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
