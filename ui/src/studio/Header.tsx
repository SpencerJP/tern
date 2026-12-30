// The top of the page, which is the same whatever is on show.

import { useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import { MidiButton } from "../MidiButton";
import { attempt } from "./actions";
import { Field, Press, SHAPES } from "./controls";
import type { View } from "./feature";
import type { SongInfo, TrackInfo } from "./generated/song";
import { Menu, Stay } from "./Menu";
import { Place } from "./Place";
import { here, toggle, transport } from "./player";
import { record, recording } from "./record";
import { roomy } from "./screen";
import { set, useSettings } from "./settings";
import { tempoAt } from "./song";
import { Songs } from "./SongPanel";
import { redo, undo, undoing } from "./undoing";
import { useAt } from "./useAt";

/** The tempo where the playhead is. */
function TempoField({ info }: { info: SongInfo }) {
  const bpm = useAt((tick) => tempoAt(info.tempo, tick).bpm);
  return (
    <Field
      says="Tempo in beats a minute"
      unit="BPM"
      className="tempo"
      value={bpm}
      onChange={(bpm) => attempt({ type: "tempo.set", at: tempoAt(info.tempo, here()).at, bpm })}
    />
  );
}

function Transport({ info, track }: { info: SongInfo; track: TrackInfo | undefined }) {
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const armed = useSyncExternalStore(recording.subscribe, recording.get);
  const { loop } = info;
  return (
    <div className="transport">
      <button
        type="button"
        className="play"
        aria-label={playing ? "Stop" : "Play"}
        title={playing ? "Stop (Space)" : "Play (Space)"}
        onClick={toggle}
      >
        <svg viewBox="0 0 24 24" aria-hidden>
          <path d={SHAPES[playing ? "stop" : "play"]} />
        </svg>
      </button>
      <Press
        shape="record"
        says={armed ? "Stop recording" : "Record"}
        hotkey="R"
        className="record"
        on={armed}
        onClick={record}
      />
      <TempoField info={info} />
      {roomy.use() && <Metronome />}
      {loop && (
        <Press
          shape="loop"
          says="Loop"
          hotkey="L"
          on={loop.on}
          onClick={() => attempt({ type: "loop", ...loop, on: !loop.on })}
        />
      )}
      <Place name="transport" track={track} />
    </div>
  );
}

function Metronome() {
  const { metronome } = useSettings();
  return (
    <Press
      shape="metronome"
      says="Metronome"
      hotkey="M"
      on={metronome}
      onClick={() => set({ metronome: !metronome })}
    />
  );
}

/** For whatever was done last, in the song or in the sound of any track. */
function History() {
  const { undo: back, redo: again } = useSyncExternalStore(undoing.subscribe, undoing.get);
  return (
    <div className="history">
      <button type="button" className="quiet" aria-label="Undo" title="Undo (Ctrl Z)" disabled={!back} onClick={() => void undo()}>
        <Icon name="undo" />
      </button>
      <button type="button" className="quiet" aria-label="Redo" title="Redo (Ctrl Y)" disabled={!again} onClick={() => void redo()}>
        <Icon name="redo" />
      </button>
    </div>
  );
}

function LowCpu() {
  const { light } = useSettings();
  return (
    <Press
      shape="light"
      says="Low CPU: fewer voices while playing. Files are made in full."
      on={light}
      onClick={() => set({ light: !light })}
    />
  );
}

type Props = {
  info: SongInfo;
  track: TrackInfo | undefined;
  view: View;
  views: readonly (readonly [View, string])[];
  setView: (view: View) => void;
};

export function Header({ info, track, view, views, setView }: Props) {
  const wide = roomy.use();
  return (
    <header>
      <h1>
        <Icon name="tern" />
        <span>Tern Studio</span>
      </h1>
      {wide && <Songs />}
      <Transport info={info} track={track} />
      <div className="views" role="group" aria-label="Show">
        {views.map(([name, says]) => (
          <button key={name} type="button" aria-pressed={view === name} onClick={() => setView(name)}>
            {says}
          </button>
        ))}
      </div>
      <History />
      <Menu says="More">
        {!wide && <Metronome />}
        <Place name="header" track={track} />
        <LowCpu />
        <Stay>
          <MidiButton words />
        </Stay>
      </Menu>
    </header>
  );
}
