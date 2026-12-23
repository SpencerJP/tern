import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "./Icon";
import { deletePreset, listPresets, loadPreset, savePreset, store } from "./connection";

type Props = {
  presets: readonly string[];
  patch: string;
  connected: boolean;
};

/** The categories offered when saving. Presets may carry others. */
const TAGS = ["Bass", "Lead", "Pad", "Keys", "Pluck", "FX", "Drum"];

/** The category of presets saved here. No tag has an empty name or this one. */
const YOURS = "*";

/** A keyboard is at hand, so a field can take the focus without covering half the screen. */
const typing = () => window.matchMedia("(pointer: fine)").matches;

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** The first of "name 2", "name 3", ... that is free, or counting from another number. */
function unused(presets: readonly string[], name: string, first = 2) {
  const stem = name.replace(/ \d+$/, "") || "Patch";
  for (let i = first; ; i += 1) {
    if (!presets.some((p) => same(p, `${stem} ${i}`))) return `${stem} ${i}`;
  }
}

/** Why the synth would refuse a name, or nothing. The same rules as `check_name` in Rust. */
function refusal(name: string) {
  if (!name) return "Give the preset a name.";
  if ([...name].length > 64) return "A name can be 64 characters at most.";
  if (same(name, "Init")) return "Init is built in. Use another name.";
  if (/[\\/:*?"<>|\p{Cc}]/u.test(name)) return 'A name cannot contain \\ / : * ? " < > |';
  if (name.startsWith(".") || name.endsWith(".")) return "A name cannot start or end with a dot.";
  if (/^(con|prn|aux|nul|com\d|lpt\d)\s*(\.|$)/i.test(name)) return "Windows reserves that name.";
  return "";
}

/** The preset's name in the header, with stepping, browsing and saving. */
export function Presets({ presets, patch, connected }: Props) {
  const [open, setOpen] = useState<"" | "browse" | "save">("");
  /** The category on show, kept while the panel is shut. */
  const [only, setOnly] = useState("");
  const [saved, setSaved] = useState("");
  const whole = useRef<HTMLDivElement>(null);
  const name = useRef<HTMLButtonElement>(null);
  const saver = useRef<HTMLButtonElement>(null);

  const at = presets.indexOf(patch);
  const step = (by: number) => {
    // From a patch that is not in the list, forward is the first and back the last.
    const from = at < 0 && by > 0 ? -1 : Math.max(at, 0);
    const next = presets[(from + by + presets.length) % presets.length];
    if (next) loadPreset(next);
  };
  const toggle = (panel: "browse" | "save") => {
    if (open === panel) return setOpen("");
    listPresets();
    setOpen(panel);
  };
  /** Shuts the panel and puts the focus back on the button that opened it. */
  const close = () => {
    (open === "save" ? saver : name).current?.focus();
    setOpen("");
  };

  useEffect(() => {
    if (!saved) return;
    const timer = setTimeout(() => setSaved(""), 2000);
    return () => clearTimeout(timer);
  }, [saved]);

  // A click anywhere else, or Escape, puts the panel away.
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!whole.current?.contains(e.target as Node)) setOpen("");
    };
    const escape = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("keydown", escape);
    };
  });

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
      <button
        type="button"
        ref={name}
        className="current"
        aria-label={`Presets: ${patch}`}
        aria-haspopup="dialog"
        aria-expanded={open === "browse"}
        title={`${patch} (browse presets)`}
        disabled={!connected}
        onClick={() => toggle("browse")}
      >
        <span>{patch}</span>
        <Icon name="down" />
      </button>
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
        ref={saver}
        className="quiet keep"
        aria-label="Save preset"
        aria-haspopup="dialog"
        aria-expanded={open === "save"}
        title="Save preset"
        disabled={!connected}
        onClick={() => toggle("save")}
      >
        <Icon name="save" />
      </button>
      {saved && (
        <span className="toast" role="status">
          Saved “{saved}”
        </span>
      )}
      {open === "browse" && (
        <Browser presets={presets} patch={patch} only={only} setOnly={setOnly} close={close} />
      )}
      {open === "save" && (
        <Save
          presets={presets}
          patch={patch}
          close={close}
          save={(under, tags) => {
            savePreset(under, tags);
            setSaved(under);
            close();
          }}
        />
      )}
    </div>
  );
}

function Shut({ close }: { close: () => void }) {
  return (
    <button type="button" className="quiet" aria-label="Close" title="Close" onClick={close}>
      <Icon name="close" />
    </button>
  );
}

type BrowserProps = {
  presets: readonly string[];
  patch: string;
  only: string;
  setOnly: (only: string) => void;
  close: () => void;
};

/** Finding, loading and deleting presets. */
function Browser({ presets, patch, only, setOnly, close }: BrowserProps) {
  const { tags, builtIn } = useSyncExternalStore(store.subscribe, store.get);
  const [search, setSearch] = useState("");
  /** The preset a second click would delete. */
  const [deleting, setDeleting] = useState("");
  const panel = useRef<HTMLDivElement>(null);

  // Opens at the current preset.
  useEffect(() => {
    const current = panel.current?.querySelector<HTMLElement>('li [aria-current="true"]');
    (current ?? panel.current)?.focus({ preventScroll: true });
    current?.scrollIntoView({ block: "nearest" });
  }, []);

  const yours = (preset: string) => preset !== "Init" && !builtIn.includes(preset);
  const inside = (category: string) =>
    presets.filter((p) =>
      category === YOURS ? yours(p) : !category || tags[p]?.includes(category),
    );
  const categories = [
    "",
    YOURS,
    ...new Set([...TAGS, ...Object.values(tags).flatMap((t) => t ?? [])]),
  ].filter((c) => !c || inside(c).length > 0);
  // The last preset of a category may have just been deleted.
  const chosen = categories.includes(only) ? only : "";
  const wanted = search.trim().toLowerCase();
  const shown = inside(chosen).filter((p) =>
    [p, ...(tags[p] ?? [])].some((text) => text.toLowerCase().includes(wanted)),
  );
  const load = (preset: string) => {
    loadPreset(preset);
    close();
  };
  const label = (category: string) =>
    category === YOURS ? "Yours" : category || "All";

  return (
    <div className="panel browser" role="dialog" aria-label="Presets" ref={panel} tabIndex={-1}>
      <div className="panel-head">
        <input
          type="search"
          aria-label="Search presets"
          placeholder={`Search ${presets.length} presets`}
          autoComplete="off"
          spellCheck={false}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && wanted && shown[0] && load(shown[0])}
        />
        <Shut close={close} />
      </div>
      <div className="categories" role="group" aria-label="Category">
        {categories.map((category) => (
          <button
            key={category}
            type="button"
            aria-pressed={chosen === category}
            onClick={() => setOnly(category)}
          >
            {label(category)}
            <small>{inside(category).length}</small>
          </button>
        ))}
      </div>
      <div className="results">
        {shown.length === 0 && (
          <div className="nothing">
            <p>
              Nothing called “{search.trim()}” in {label(chosen)}.
            </p>
            <button
              type="button"
              className="solid"
              onClick={() => {
                setSearch("");
                setOnly("");
              }}
            >
              Show all presets
            </button>
          </div>
        )}
        <ul>
          {shown.map((preset) => (
            <li key={preset} className={preset === patch ? "on" : undefined}>
              <button
                type="button"
                className="load"
                aria-current={preset === patch}
                onClick={() => load(preset)}
              >
                <span>{preset}</span>
                <small>{tags[preset]?.filter((t) => t !== chosen).join(", ")}</small>
              </button>
              {yours(preset) && (
                <button
                  type="button"
                  className={deleting === preset ? "delete sure" : "quiet delete"}
                  aria-label={deleting === preset ? `really delete ${preset}` : `delete ${preset}`}
                  title="Delete"
                  onBlur={() => setDeleting("")}
                  onClick={(e) => {
                    // Safari does not focus a clicked button, and the blur is what disarms it.
                    e.currentTarget.focus();
                    if (deleting !== preset) return setDeleting(preset);
                    deletePreset(preset);
                    setDeleting("");
                    panel.current?.focus();
                  }}
                >
                  {deleting === preset ? "Delete?" : <Icon name="remove" />}
                </button>
              )}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}

type SaveProps = {
  presets: readonly string[];
  patch: string;
  close: () => void;
  save: (name: string, tags: string[]) => void;
};

/** Naming and categorising the sound, and saying beforehand what saving will replace. */
function Save({ presets, patch, close, save }: SaveProps) {
  const { tags, builtIn } = useSyncExternalStore(store.subscribe, store.get);
  // "Init" is built in, so a new sound is saved under another name.
  const [typed, setTyped] = useState(() =>
    patch === "Init" || !patch ? unused(presets, "Patch", 1) : patch,
  );
  /** Categories chosen here. Until one is touched, the current preset's. */
  const [chosen, setChosen] = useState<string[] | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLFormElement>(null);

  useEffect(() => {
    if (typing()) field.current?.select();
    else panel.current?.focus();
  }, []);

  const name = typed.trim();
  const mine = chosen ?? [...(tags[patch] ?? [])];
  const offered = [...new Set([...TAGS, ...Object.values(tags).flatMap((t) => t ?? []), ...mine])];
  const wrong = refusal(name);
  const taken = presets.find((p) => same(p, name));
  const copy = taken && !wrong ? unused(presets, name) : "";
  const note =
    wrong ||
    (!taken
      ? "A new preset."
      : builtIn.includes(taken)
        ? `Replaces the built-in “${taken}”. Deleting yours brings it back.`
        : `Replaces your preset “${taken}”.`);

  return (
    <form
      className="panel save"
      role="dialog"
      aria-label="Save preset"
      ref={panel}
      tabIndex={-1}
      onSubmit={(e) => {
        e.preventDefault();
        if (!wrong) save(name, mine);
      }}
    >
      <div className="panel-head">
        <h2>Save preset</h2>
        <Shut close={close} />
      </div>
      <label>
        Name
        <input
          ref={field}
          value={typed}
          maxLength={64}
          autoComplete="off"
          spellCheck={false}
          aria-invalid={!!wrong}
          onChange={(e) => setTyped(e.target.value)}
        />
      </label>
      <div className="chips" role="group" aria-label="Categories">
        {offered.map((tag) => (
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
      <p className={wrong ? "note wrong" : taken ? "note warn" : "note"} aria-live="polite">
        {note}
      </p>
      <div className="actions">
        <button type="submit" className="solid" disabled={!!wrong}>
          {taken && !wrong ? "Replace" : "Save"}
        </button>
        {copy && (
          <button type="button" className="other" onClick={() => save(copy, mine)}>
            Save as “{copy}”
          </button>
        )}
      </div>
    </form>
  );
}
