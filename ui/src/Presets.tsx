import { useState } from "react";
import { listPresets, loadPreset, savePreset } from "./connection";

type Props = { presets: readonly string[]; patch: string; open: boolean; toggle: () => void };

/** The first of "name 2", "name 3", ... that is free, or counting from another number. */
function unused(presets: readonly string[], name: string, first = 2) {
  const stem = name.replace(/ \d+$/, "") || "Patch";
  const taken = new Set(presets.map((p) => p.toLowerCase()));
  for (let i = first; ; i += 1) {
    if (!taken.has(`${stem} ${i}`.toLowerCase())) return `${stem} ${i}`;
  }
}

/** Saving and choosing presets, all by mouse. */
export function Presets({ presets, patch, open, toggle }: Props) {
  /** The name a second click would overwrite. */
  const [replacing, setReplacing] = useState("");
  // "Init" is built in, so a new sound is saved under another name.
  const name = patch === "Init" || !patch ? unused(presets, "Patch", 1) : patch;
  const exists = presets.some((p) => p.toLowerCase() === name.toLowerCase());
  const at = presets.indexOf(patch);
  const step = (by: number) => {
    const next = presets[(Math.max(at, 0) + by + presets.length) % presets.length];
    if (next) loadPreset(next);
  };
  const save = (under: string) => {
    savePreset(under);
    setReplacing("");
  };

  return (
    <>
      <button type="button" aria-label="previous preset" onClick={() => step(-1)}>
        ‹
      </button>
      <button type="button" aria-label="next preset" onClick={() => step(1)}>
        ›
      </button>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => {
          listPresets();
          setReplacing("");
          toggle();
        }}
      >
        Presets
      </button>
      {open && (
        <div className="browser" role="dialog" aria-label="Presets">
          <ul>
            {presets.map((preset) => (
              <li key={preset}>
                <button
                  type="button"
                  aria-pressed={preset === patch}
                  onClick={() => loadPreset(preset)}
                >
                  {preset}
                </button>
              </li>
            ))}
          </ul>
          <p>
            {replacing === name ? (
              <button type="button" onClick={() => save(name)}>
                Replace “{name}”?
              </button>
            ) : (
              <button type="button" onClick={() => (exists ? setReplacing(name) : save(name))}>
                Save “{name}”
              </button>
            )}
            {exists && (
              <button type="button" onClick={() => save(unused(presets, name))}>
                Save as “{unused(presets, name)}”
              </button>
            )}
            <button type="button" onClick={toggle}>
              Close
            </button>
          </p>
        </div>
      )}
    </>
  );
}
