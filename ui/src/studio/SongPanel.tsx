import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import { GuideLink } from "./GuideLink";
import type { About } from "./files";
import { library } from "./saving";
import {
  carried,
  duplicate,
  exportMidi,
  exportSong,
  exportWav,
  importFile,
  newSong,
  openKept,
  remove,
  rename,
  saying,
  shareSong,
} from "./songs";

/** iPhones go by the types, and the rest by the endings. */
const FILES = ".json,.mid,.midi,application/json,audio/midi,audio/x-midi,audio/mid";

const when = (time: number) =>
  new Date(time).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

/** The song's name in the header, which opens the list of them. */
export function Songs() {
  const { now } = useSyncExternalStore(library.subscribe, library.get);
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const close = () => {
    button.current?.focus();
    setOpen(false);
  };
  return (
    <div className="songs">
      <button
        type="button"
        ref={button}
        className="current"
        aria-label={`Songs: ${now.name}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={`${now.name} (songs and files)`}
        onClick={() => setOpen(!open)}
      >
        <span>{now.name}</span>
        <Icon name="down" />
      </button>
      {open && (
        <>
          {/* Takes the click that puts the panel away, or that would draw a note as well. */}
          <div className="shade" onClick={close} />
          <Panel close={close} />
        </>
      )}
    </div>
  );
}

function Panel({ close }: { close: () => void }) {
  const { songs, now } = useSyncExternalStore(library.subscribe, library.get);
  const panel = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  /** The song that a second click would delete. */
  const [deleting, setDeleting] = useState("");
  /** What came of the last thing done, or went wrong with it. */
  const [says, setSays] = useState<{ wrong: boolean; lines: string[] }>();
  const [busy, setBusy] = useState(false);
  /** How much of a WAV file is done, while there is one being made. */
  const [part, setPart] = useState<number>();
  const making = useRef<AbortController>(undefined);
  const [imports] = useState(carried);

  useEffect(() => {
    panel.current?.focus();
    const escape = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, []);
  // A file that nobody waits for is not made.
  useEffect(() => () => making.current?.abort(), []);

  /** One thing at a time. Shuts the panel if there is nothing to say and `then` asks for it. */
  const run = async (act: () => Promise<string[] | void> | void, then?: "close") => {
    if (busy) return;
    setBusy(true);
    setSays(undefined);
    try {
      const lines = (await act()) ?? [];
      if (lines.length) setSays({ wrong: false, lines });
      else if (then) close();
    } catch (error) {
      setSays({ wrong: true, lines: [saying(error)] });
    }
    setBusy(false);
  };
  const link = () =>
    run(async () => {
      const made = shareSong();
      // Safari only lets a click copy what is yet to come in this way.
      const text = made.then((address) => new Blob([address], { type: "text/plain" }));
      await Promise.all([made, navigator.clipboard.write([new ClipboardItem({ "text/plain": text })])]);
      return ["Copied a link that opens a copy of this song."];
    });
  const wav = () =>
    run(async () => {
      making.current = new AbortController();
      setPart(0);
      try {
        return (await exportWav(setPart, making.current.signal)).says;
      } finally {
        making.current = undefined;
        setPart(undefined);
      }
    });
  const listed = songs.some((s) => s.id === now.id) ? songs : [now, ...songs];
  return (
    <div className="panel save" role="dialog" aria-label="Songs" ref={panel} tabIndex={-1}>
      <div className="panel-head">
        <input
          key={now.id}
          aria-label="The song's name"
          title="The song's name"
          autoComplete="off"
          spellCheck={false}
          maxLength={60}
          defaultValue={now.name}
          // At once: a click outside takes the panel away before it can blur.
          onChange={(e) => rename(e.target.value)}
          onBlur={(e) => (e.target.value = library.get().now.name)}
          onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        />
        <button type="button" className="quiet" aria-label="Close" title="Close" onClick={close}>
          <Icon name="close" />
        </button>
      </div>
      <div className="files" role="group" aria-label="Export this song">
        <span>Export</span>
        <button type="button" disabled={busy} title="A copy of the song, with its sounds" onClick={() => run(async () => void (await exportSong()))}>
          Song file
        </button>
        <button type="button" disabled={busy} title="A sound file, 48 kHz and 32-bit float" onClick={wav}>
          WAV
        </button>
        <button type="button" disabled={busy} title="The notes alone, for other programs" onClick={() => run(() => void exportMidi())}>
          MIDI
        </button>
        <button type="button" disabled={busy} title="Copies a link that opens a copy of the song" onClick={link}>
          Link
        </button>
      </div>
      {part !== undefined && (
        <div className="making">
          <progress aria-label="Making the WAV file" value={part} />
          <button type="button" onClick={() => making.current?.abort()}>
            Stop
          </button>
        </div>
      )}
      {imports.length > 0 && (
        <p className="note">
          A song file of this carries imported sounds: {imports.slice(0, 5).join(", ")}
          {imports.length > 5 && ` and ${imports.length - 5} more`}. If others made them, check that you
          may pass them on.
        </p>
      )}
      {says?.lines.map((line) => (
        <p key={line} className={says.wrong ? "note wrong" : "note warn"} role="status">
          {line}
        </p>
      ))}
      <div className="files">
        <span>Songs</span>
        <button type="button" disabled={busy} onClick={() => run(() => newSong(), "close")}>
          <Icon name="add" />
          New
        </button>
        <button
          type="button"
          disabled={busy}
          title="Open a song file or a MIDI file as a new song"
          onClick={() => picker.current?.click()}
        >
          Import
        </button>
        <input
          type="file"
          hidden
          ref={picker}
          accept={FILES}
          onChange={(e) => {
            const file = e.target.files?.[0];
            // So that the same one can be chosen again.
            e.target.value = "";
            if (file) void run(() => importFile(file), "close");
          }}
        />
      </div>
      <ul>
        {listed.map((about) => (
          <Row
            key={about.id}
            about={about}
            on={about.id === now.id}
            busy={busy}
            sure={deleting === about.id}
            setSure={(sure) => setDeleting(sure ? about.id : "")}
            open={() => (about.id === now.id ? close() : void run(() => openKept(about), "close"))}
            copy={() => void run(() => duplicate(about))}
            remove={() => {
              void run(() => remove(about));
              panel.current?.focus();
            }}
          />
        ))}
      </ul>
      <GuideLink />
    </div>
  );
}

function Row(props: {
  about: About;
  on: boolean;
  busy: boolean;
  /** Whether it has been asked once to delete it. */
  sure: boolean;
  setSure: (sure: boolean) => void;
  open: () => void;
  copy: () => void;
  remove: () => void;
}) {
  const { about, on, busy, sure, setSure, open, copy, remove } = props;
  const { name, changed } = about;
  return (
    <li className={on ? "on" : undefined}>
      <button type="button" className="load" aria-current={on} disabled={busy} onClick={open}>
        <span>{name}</span>
        <small>{changed ? when(changed) : "New"}</small>
      </button>
      {/* One that is not saved yet has nothing to copy or delete. */}
      {changed > 0 && (
        <>
          <button type="button" className="quiet" aria-label={`duplicate ${name}`} title="Duplicate" disabled={busy} onClick={copy}>
            <svg className="icon" viewBox="0 0 24 24" aria-hidden>
              <path d="M9 9h11v11H9zM5 15H4V4h11v1" />
            </svg>
          </button>
          <button
            type="button"
            className={sure ? "sure" : "quiet"}
            aria-label={sure ? `really delete ${name}` : `delete ${name}`}
            title="Delete"
            disabled={busy}
            onBlur={() => setSure(false)}
            onClick={(e) => {
              // Safari does not focus a clicked button, and the blur is what disarms it.
              e.currentTarget.focus();
              setSure(!sure);
              if (sure) remove();
            }}
          >
            {sure ? "Delete?" : <Icon name="remove" />}
          </button>
        </>
      )}
    </li>
  );
}
