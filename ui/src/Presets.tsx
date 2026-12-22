import { type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "./Icon";
import { deletePreset, listPresets, loadPreset, savePreset, store } from "./connection";

type Props = {
  presets: readonly string[];
  patch: string;
  open: boolean;
  close: () => void;
  show: () => void;
  /** The field that names the patch. */
  children: ReactNode;
};

/** The tags offered when saving. Presets may carry others. */
const TAGS = ["Bass", "Lead", "Pad", "Keys", "Pluck", "FX", "Drum"];

/** The first of "name 2", "name 3", ... that is free, or counting from another number. */
function unused(presets: readonly string[], name: string, first = 2) {
  const stem = name.replace(/ \d+$/, "") || "Patch";
  const taken = new Set(presets.map((p) => p.toLowerCase()));
  for (let i = first; ; i += 1) {
    if (!taken.has(`${stem} ${i}`.toLowerCase())) return `${stem} ${i}`;
  }
}

/** Saving, choosing and deleting presets, all by mouse. */
export function Presets({ presets, patch, open, close, show, children }: Props) {
  /** The preset a second click would overwrite or delete. */
  const [replacing, setReplacing] = useState("");
  const [deleting, setDeleting] = useState("");
  const [saved, setSaved] = useState("");
  const whole = useRef<HTMLDivElement>(null);
  const { tags, builtIn } = useSyncExternalStore(store.subscribe, store.get);
  /** The only tag to list, or all of them. */
  const [only, setOnly] = useState("");
  /** Tags chosen for saving. Until one is touched, the current preset's. */
  const [chosen, setChosen] = useState<string[] | null>(null);
  const mine = chosen ?? [...(tags[patch] ?? [])];
  const offered = [...new Set([...TAGS, ...Object.values(tags).flatMap((t) => t ?? [])])];
  const shown = presets.filter((p) => !only || tags[p]?.includes(only));
  // "Init" is built in, so a new sound is saved under another name.
  const name = patch === "Init" || !patch ? unused(presets, "Patch", 1) : patch;
  const exists = presets.some((p) => p.toLowerCase() === name.toLowerCase());
  const at = presets.indexOf(patch);
  const step = (by: number) => {
    const next = presets[(Math.max(at, 0) + by + presets.length) % presets.length];
    if (next) loadPreset(next);
  };
  const save = (under: string) => {
    savePreset(under, mine);
    listPresets();
    setSaved(under);
    close();
  };

  useEffect(() => {
    if (!saved) return;
    const timer = setTimeout(() => setSaved(""), 2000);
    return () => clearTimeout(timer);
  }, [saved]);

  // A click anywhere else puts the list away.
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!whole.current?.contains(e.target as Node)) close();
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [open, close]);

  return (
    <div className="presets" ref={whole}>
      <button
        type="button"
        className="quiet"
        aria-label="previous preset"
        title="Previous preset"
        onClick={() => step(-1)}
      >
        <Icon name="back" />
      </button>
      {children}
      <button
        type="button"
        className="quiet"
        aria-label="next preset"
        title="Next preset"
        onClick={() => step(1)}
      >
        <Icon name="next" />
      </button>
      <button
        type="button"
        className="quiet"
        aria-label="Presets"
        title="All presets and saving"
        aria-expanded={open}
        onClick={() => {
          if (open) return close();
          listPresets();
          setReplacing("");
          setDeleting("");
          setChosen(null);
          show();
        }}
      >
        <Icon name="list" />
      </button>
      {saved && <span className="toast" role="status">Saved “{saved}”</span>}
      {open && (
        <div className="browser" role="dialog" aria-label="Presets">
          <div className="saving">
            {replacing === name ? (
              <button type="button" className="solid" onClick={() => save(name)}>
                Replace “{name}”?
              </button>
            ) : (
              <button
                type="button"
                className="solid"
                onClick={() => (exists ? setReplacing(name) : save(name))}
              >
                Save “{name}”
              </button>
            )}
            {exists && (
              <button
                type="button"
                className="quiet"
                onClick={() => save(unused(presets, name))}
              >
                Save as “{unused(presets, name)}”
              </button>
            )}
            <button
              type="button"
              className="quiet shut"
              aria-label="Close"
              title="Close"
              onClick={close}
            >
              <Icon name="close" />
            </button>
          </div>
          <div className="tags" role="group" aria-label="Tags to save with">
            <span>Save as</span>
            {TAGS.map((tag) => (
              <button
                key={tag}
                type="button"
                aria-pressed={mine.includes(tag)}
                onClick={() =>
                  setChosen(mine.includes(tag) ? mine.filter((t) => t !== tag) : [...mine, tag])
                }
              >
                {tag}
              </button>
            ))}
          </div>
          <div className="tags filtering" role="group" aria-label="Show">
            <span>Show</span>
            {["", ...offered].map((tag) => (
              <button key={tag} type="button" aria-pressed={only === tag} onClick={() => setOnly(tag)}>
                {tag || "All"}
              </button>
            ))}
          </div>
          <ul>
            {shown.map((preset) => (
              <li key={preset}>
                <button
                  type="button"
                  aria-pressed={preset === patch}
                  onClick={() => {
                    loadPreset(preset);
                    close();
                  }}
                >
                  {preset}
                  <small>{tags[preset]?.join(", ")}</small>
                </button>
                {preset !== "Init" && !builtIn.includes(preset) && (
                  <button
                    type="button"
                    className={deleting === preset ? "quiet delete sure" : "quiet delete"}
                    aria-label={`delete ${preset}`}
                    title="Delete"
                    onClick={() => {
                      if (deleting !== preset) return setDeleting(preset);
                      deletePreset(preset);
                      setDeleting("");
                    }}
                  >
                    {deleting === preset ? "Delete?" : <Icon name="remove" />}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
