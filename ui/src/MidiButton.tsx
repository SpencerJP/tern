import { useSyncExternalStore } from "react";
import { connectMidi, midi, midiSupported } from "./midi";

/** Connects a MIDI keyboard, where the browser can. With `words` it says in full how that is. */
export function MidiButton({ words = false }: { words?: boolean }) {
  const { status, inputs } = useSyncExternalStore(midi.subscribe, midi.get);
  if (!midiSupported) return null;
  const connected = status === "on" && inputs > 0;
  const says = {
    off: "Connect a MIDI keyboard",
    asking: "Waiting for the browser to allow MIDI",
    refused: "The browser did not allow MIDI. Click to try again.",
    on: connected ? "MIDI keyboard connected" : "No MIDI keyboard found. Plug one in.",
  }[status];
  return (
    <button
      type="button"
      className={connected ? "midi on" : "midi quiet"}
      aria-label={says}
      title={says}
      onClick={connectMidi}
    >
      {words ? says : "MIDI"}
    </button>
  );
}
