// The sound of the chosen pad: which it is, and its part in the track.

import { type CSSProperties, useRef, useState } from "react";
import { attempt } from "../../actions";
import { choosePad, hearPad, HIGHEST, LOWEST, movePad, padHue, setPad, usePad } from "./drums";
import { startReorder } from "../../reorder";
import type { Pad, PadSource } from "../../generated/song";
import { PRESETS, SOUNDS } from "./kits";
import { side } from "../../lanes";

const FACTORY = "factory/";
const CHOKES = [1, 2, 3, 4, 5, 6, 7, 8];
/** As `crates/song/src/pads.rs`. */
const DECAY = [0.02, 4] as const;
const TONE = [200, 20_000] as const;
const PLAIN = { tune: 0, start: 0, decay: DECAY[1], tone: TONE[1], drive: 0 };

const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const noteName = (note: number) => `${NAMES[note % 12]}${Math.floor(note / 12) - 1}`;

/** Where on a slider a value is, and the value at a place, for one that is heard by its ratio. */
const along = (value: number, [low, high]: readonly [number, number]) => Math.log(value / low) / Math.log(high / low);
const at = (place: number, [low, high]: readonly [number, number]) => low * (high / low) ** place;

/** A slider whose every drag, or press of a key, is one step to undo. Twice on it puts it back. */
function Row(props: {
  says: string;
  tip: string;
  value: number;
  shown: string;
  range: readonly [low: number, high: number, step: number];
  usual: number;
  onChange: (value: number, join: boolean) => void;
}) {
  const { says, tip, value, shown, range, usual, onChange } = props;
  const begun = useRef(false);
  return (
    <label className="setting" title={`${tip} Double-click to reset.`}>
      <span>{says}</span>
      <input
        type="range"
        aria-label={says}
        aria-valuetext={shown}
        min={range[0]}
        max={range[1]}
        step={range[2]}
        value={value}
        onPointerDown={() => (begun.current = false)}
        onKeyDown={(e) => !e.repeat && (begun.current = false)}
        onPointerUp={(e) => e.currentTarget.blur()}
        onDoubleClick={() => onChange(usual, false)}
        onChange={(e) => {
          onChange(Number(e.target.value), begun.current);
          begun.current = true;
        }}
      />
      <output>{shown}</output>
    </label>
  );
}

/** What a pad with this sound is likely to be called. */
function nameOf(source: PadSource) {
  if (source.kind === "tern") return source.preset || source.patch.replace(FACTORY, "");
  return SOUNDS.find(([key]) => key === source.sound)?.[1] ?? source.sound;
}

export function DrumSound({ track, pads }: { track: number; pads: readonly Pad[] }) {
  const pad = usePad(pads);
  const [typed, setTyped] = useState<string | null>(null);

  const free = () => {
    for (let note = LOWEST; note <= HIGHEST; note++) if (!pads.some((p) => p.note === note)) return note;
  };
  const add = () => {
    const note = free();
    if (note === undefined) return;
    const source: PadSource = { kind: "sample", sound: "rim", ...PLAIN };
    attempt({ type: "pad.add", track, pad: { note, name: "Rim", source } });
    choosePad(note);
  };

  const chooser = (
    <div
      className="chooser"
      role="group"
      aria-label="Pad"
      onPointerDown={(e) => startReorder(e, "button:not(.add)", "across", (from, to) => movePad(track, pads, from, to))}
    >
      {pads.map((p, i) => (
        <button
          key={p.note}
          type="button"
          style={{ "--hue": padHue(p) } as CSSProperties}
          aria-pressed={p.note === pad?.note}
          onClick={() => {
            choosePad(p.note);
            hearPad(p.note);
          }}
        >
          {p.name || `Pad ${i + 1}`}
        </button>
      ))}
      <button type="button" className="add" disabled={free() === undefined} title="Add a pad" onClick={add}>
        + Pad
      </button>
    </div>
  );
  if (!pad) return <div className="padsound">{chooser}</div>;

  const { source } = pad;
  const change = (to: Partial<Pad>, join = false) => setPad(track, { ...pad, ...to }, join);
  const shape = (to: object, join: boolean) => change({ source: { ...source, ...to } as PadSource }, join);
  const sound = source.kind === "sample" ? source.sound : source.kind === "tern" ? source.patch : "";
  const pick = (key: string) => {
    const next: PadSource = key.startsWith(FACTORY)
      ? { kind: "tern", patch: key, preset: key.slice(FACTORY.length), note: 48, tune: 0 }
      : { kind: "sample", sound: key, ...PLAIN };
    // A name that someone typed stays.
    const name = !pad.name || pad.name === nameOf(source) ? nameOf(next) : pad.name;
    change({ source: next, name });
    hearPad(pad.note);
  };
  const semitones = (n: number) => `${n > 0 ? "+" : ""}${n} st`;
  const percent = (n: number) => `${Math.round(n * 100)}%`;
  const gain = pad.gain_db ?? 0;

  return (
    <div className="padsound">
      {chooser}
      <div className="settings">
        <fieldset>
          <legend>Sound</legend>
          <label className="setting">
            <span>Name</span>
            <input
              value={typed ?? pad.name}
              maxLength={60}
              onChange={(e) => setTyped(e.target.value)}
              onBlur={() => {
                if (typed !== null && typed !== pad.name) change({ name: typed });
                setTyped(null);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                else if (e.key === "Escape") setTyped(null);
              }}
            />
          </label>
          <label className="setting">
            <span>Plays</span>
            <select
              value={sound}
              title="One of our drum sounds, or a preset of Tern's on a synth of its own."
              onChange={(e) => {
                pick(e.target.value);
                e.target.blur();
              }}
            >
              <optgroup label="Drum sounds">
                {SOUNDS.map(([key, name]) => (
                  <option key={key} value={key}>
                    {name}
                  </option>
                ))}
              </optgroup>
              <optgroup label="Tern presets">
                {PRESETS.map((name) => (
                  <option key={name} value={FACTORY + name}>
                    {name}
                  </option>
                ))}
              </optgroup>
              {/* A song's own patch, which this cannot choose again. */}
              {source.kind === "tern" && !sound.startsWith(FACTORY) && <option value={sound}>{nameOf(source)}</option>}
            </select>
          </label>
          <button type="button" onClick={() => hearPad(pad.note)}>
            Hear it
          </button>
        </fieldset>
        {source.kind === "sample" && (
          <fieldset>
            <legend>Shape</legend>
            <Row says="Tune" tip="Semitones up or down." value={source.tune} shown={semitones(source.tune)} range={[-24, 24, 1]} usual={0} onChange={(tune, join) => shape({ tune }, join)} />
            <Row says="Start" tip="How far into the sound a hit begins." value={source.start} shown={percent(source.start)} range={[0, 0.9, 0.01]} usual={0} onChange={(start, join) => shape({ start }, join)} />
            <Row says="Decay" tip="How long it rings. All the way up leaves it as it is." value={along(source.decay, DECAY)} shown={source.decay >= DECAY[1] ? "Full" : `${source.decay.toFixed(2)} s`} range={[0, 1, 0.01]} usual={1} onChange={(to, join) => shape({ decay: at(to, DECAY) }, join)} />
            <Row says="Tone" tip="A low-pass filter. All the way up is no filter." value={along(source.tone, TONE)} shown={source.tone >= TONE[1] ? "Open" : `${Math.round(source.tone)} Hz`} range={[0, 1, 0.01]} usual={1} onChange={(to, join) => shape({ tone: at(to, TONE) }, join)} />
            <Row says="Drive" tip="Distortion." value={source.drive} shown={percent(source.drive)} range={[0, 1, 0.01]} usual={0} onChange={(drive, join) => shape({ drive }, join)} />
          </fieldset>
        )}
        {source.kind === "tern" && (
          <fieldset>
            <legend>Note</legend>
            <Row says="Note" tip="The note of the preset that a hit plays." value={source.note} shown={noteName(source.note)} range={[12, 96, 1]} usual={48} onChange={(note, join) => shape({ note }, join)} />
            <Row says="Tune" tip="Semitones up or down from that." value={source.tune} shown={semitones(source.tune)} range={[-24, 24, 1]} usual={0} onChange={(tune, join) => shape({ tune }, join)} />
          </fieldset>
        )}
        <fieldset>
          <legend>Mix</legend>
          <Row says="Volume" tip="How loud this pad is." value={gain} shown={`${gain.toFixed(1)} dB`} range={[-48, 12, 0.5]} usual={0} onChange={(gain_db, join) => change({ gain_db }, join)} />
          <Row says="Pan" tip="Left or right." value={pad.pan ?? 0} shown={side(pad.pan ?? 0)} range={[-1, 1, 0.02]} usual={0} onChange={(pan, join) => change({ pan: Math.abs(pan) < 0.05 ? 0 : pan }, join)} />
          <label className="setting">
            <span>Choke</span>
            <select
              value={pad.choke ?? 0}
              title="A hit cuts off whatever else in its group is sounding, as a closed hat does an open one."
              onChange={(e) => {
                change({ choke: Number(e.target.value) });
                e.target.blur();
              }}
            >
              <option value={0}>None</option>
              {CHOKES.map((group) => (
                <option key={group} value={group}>
                  Group {group}
                </option>
              ))}
            </select>
          </label>
          <button type="button" className="quiet" title="Takes the pad away. Its steps stay in the clips, unheard." onClick={() => attempt({ type: "pad.remove", track, note: pad.note })}>
            Remove pad
          </button>
        </fieldset>
      </div>
    </div>
  );
}
