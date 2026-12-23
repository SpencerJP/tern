import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { changedParts } from "./changed";
import { EnvEditor } from "./EnvEditor";
import { FilterView } from "./FilterView";
import { Controls } from "./Group";
import { Icon, type IconName } from "./Icon";
import { Control, Switch } from "./Knob";
import { LfoEditor } from "./LfoEditor";
import { arrange, title } from "./layout";
import { Presets } from "./Presets";
import { Sources } from "./Sources";
import { WaveView } from "./WaveView";
import { Matrix } from "./Matrix";
import { Piano } from "./Piano";
import { Rack } from "./Rack";
import { type Param, plugin, redo, rename, setNaming, store, tellWindow, undo } from "./connection";

/** Each tab shows the module slots whose names start with one of these. */
const TABS: { name: string; icon: IconName; slots: string[] }[] = [
  { name: "Osc", icon: "wave", slots: ["osc", "sub", "noise", "master"] },
  { name: "Filter", icon: "filter", slots: ["filter"] },
  { name: "Env", icon: "env", slots: ["env"] },
  { name: "LFO", icon: "lfo", slots: ["lfo"] },
  { name: "Matrix", icon: "matrix", slots: ["macro"] },
  { name: "FX", icon: "fx", slots: [] },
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
  // A new page starts at its top, not where the last one was left.
  useEffect(() => {
    window.scrollTo(0, 0);
  }, [tab]);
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
  const isOff = (slot: string) => params.get(`${slot}.on`)?.value === 0;
  const changed = changedParts(params, routes, lfos);
  /** The controls of a module, with its picture among them. */
  const groups = (slot: string) => {
    const drawn = /^osc\d$/.test(slot);
    const filter = /^filter\d$/.test(slot);
    return (
      <div className={drawn ? "groups drawn" : "groups"}>
        {filter && <FilterView slot={slot} />}
        {arrange(slot, title(slot), params, routes).map((group, i) => (
          <Controls key={group.title} group={group}>
            {drawn && i === 0 && <WaveView osc={slot} />}
          </Controls>
        ))}
      </div>
    );
  };
  const power = (slot: string) => {
    const on = params.get(`${slot}.on`);
    return on && <Switch param={on} label={on.value >= 0.5 ? "On" : "Off"} />;
  };
  // Pages with several of a thing show one at a time.
  const picked = ({ Osc: "osc", Env: "env", LFO: "lfo" } as const)[tab as "Osc" | "Env" | "LFO"];
  const shown = picked ? chosen[picked] : "";
  // Opened from its source, the one on show may be past the end of a narrow screen's row.
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    row.current
      ?.querySelector('[aria-pressed="true"]')
      ?.scrollIntoView({ block: "nearest", inline: "center" });
  }, [shown]);
  const here = [...panels.keys()].filter((slot) => tabOf(slot) === tab);
  const undoKeys = window.ipc ? ["", ""] : [" (Ctrl Z)", " (Ctrl Y)"];

  return (
    <main data-page={tab}>
      <div className="top">
        <header>
          <h1>
            <Icon name="tern" />
            <span>{plugin.product}</span>
          </h1>
          <Presets
            presets={presets}
            patch={patch}
            open={browsing}
            show={() => setBrowsing(true)}
            close={closePresets}
          >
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
          </Presets>
          <div className="history">
            <button
              type="button"
              className="quiet"
              aria-label="Undo"
              title={`Undo${undoKeys[0]}`}
              disabled={!history.undo}
              onClick={undo}
            >
              <Icon name="undo" />
            </button>
            <button
              type="button"
              className="quiet"
              aria-label="Redo"
              title={`Redo${undoKeys[1]}`}
              disabled={!history.redo}
              onClick={redo}
            >
              <Icon name="redo" />
            </button>
          </div>
          <nav aria-label="Pages">
            {TABS.map(({ name, icon }) => (
              <button
                key={name}
                type="button"
                data-tab={name}
                aria-pressed={tab === name}
                onClick={() => setTab(name)}
              >
                <Icon name={icon} />
                {name}
              </button>
            ))}
          </nav>
          {/* When all is well, a light says so. The words are there for a screen reader. */}
          <span
            className={connected ? "status on" : "status"}
            role="status"
            title={connected ? "Connected to the synth" : undefined}
          >
            <span>{connected ? "Connected" : "Not connected"}</span>
          </span>
        </header>
        <Sources sources={sources} changed={changed} onOpen={open} />
      </div>
      {error && (
        <p className="toast error" role="alert">
          {error}
        </p>
      )}
      <div className="page">
        {picked && (
          <div className="bar">
            <div className="slots" ref={row}>
              {here
                .sort((a, b) => Number(a === "master") - Number(b === "master"))
                .map((slot) => (
                  <button
                    key={slot}
                    type="button"
                    className={[
                      params.get(`${slot}.on`)?.value ? "lit" : "",
                      changed.has(slot) ? "changed" : "",
                    ].join(" ")}
                    title={changed.has(slot) ? "Changed from a new patch" : undefined}
                    aria-pressed={slot === shown}
                    onClick={() => setChosen({ ...chosen, [picked]: slot })}
                  >
                    {title(slot)}
                  </button>
                ))}
            </div>
            {power(shown)}
          </div>
        )}
        {picked && panels.has(shown) && (
          <section aria-label={title(shown)} className={isOff(shown) ? "open off" : "open"}>
            {picked === "env" && <EnvEditor slot={shown} params={params} />}
            {picked === "lfo" && (
              <LfoEditor key={shown} slot={shown} params={params} drawn={lfos.get(shown)} />
            )}
            {groups(shown)}
          </section>
        )}
        {tab === "Filter" && (
          <div className="modules">
            {here.map((slot) => (
              <section
                key={slot}
                aria-label={title(slot)}
                className={isOff(slot) ? "module off" : "module"}
              >
                <div className="head">
                  <h2 className={changed.has(slot) ? "changed" : undefined}>{title(slot)}</h2>
                  {power(slot)}
                </div>
                {groups(slot)}
              </section>
            ))}
          </div>
        )}
        {tab === "FX" && <Rack order={fxOrder} params={params} routes={routes} changed={changed} />}
        {tab === "Matrix" && (
          <div className="patching">
            <section className="module macros" aria-label="Macros">
              <div className="head">
                <h2>Macros</h2>
              </div>
              <div className="controls">
                {here.flatMap((slot) =>
                  (panels.get(slot) ?? []).map((param) => (
                    <Control key={param.id} param={param} label={title(slot)} />
                  )),
                )}
              </div>
            </section>
            <Matrix routes={routes} sources={sources} params={[...params.values()]} />
          </div>
        )}
      </div>
      {!window.ipc && <Piano />}
      <footer>
        {window.ipc ? (
          <span>
            Window size
            <button
              type="button"
              className="quiet"
              onClick={() => tellWindow({ type: "resize", width: 900, height: 560 })}
            >
              Normal
            </button>
            <button
              type="button"
              className="quiet"
              onClick={() => tellWindow({ type: "resize", width: 1200, height: 750 })}
            >
              Large
            </button>
          </span>
        ) : (
          <span className="keys">Play with A to K, black keys above. Z and X change octave.</span>
        )}
        <span>
          {plugin.branch} {plugin.commit}
        </span>
      </footer>
    </main>
  );
}
