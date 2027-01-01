// Automation: how knobs, volume and pan move along the song, drawn on the timeline.

import { type ReactNode, useSyncExternalStore } from "react";
import { type Param, store } from "../../../connection";
import { title } from "../../../layout";
import { attempt } from "../../actions";
import { placeOf } from "../../clips";
import { Press } from "../../controls";
import { groupAt } from "../../effects";
import type { Feature } from "../../feature";
import { keyOf } from "../../lanes";
import { backToLanes, hearTouches, takenOver } from "../../player";
import { GRIDS, set, useSettings } from "../../settings";
import { follow, type SongState } from "../../song";
import { Delete, Snap } from "../../tools";
import { commands } from "./commands";
import { guide } from "./guide";
import { useLayer } from "./layer";
import { dotOf, dots, followChoice, forgetLanes, knobsOf, prefs, type Row, rowOf, showLane, shownLanes } from "./rows";
import "./automation.css";

/** The row of the track being worked on. */
function useRow({ track }: SongState) {
  const { params } = useSyncExternalStore(store.subscribe, store.get);
  useSyncExternalStore(shownLanes.subscribe, shownLanes.get);
  useSyncExternalStore(dots.subscribe, dots.get);
  const knobs = knobsOf(track, params);
  return { knobs, row: track && rowOf(track, true, knobs) };
}

/** What a track's lane can move, with what has a lane already at the top. */
function LanePicker({ row, params }: { row: Row; params: ReadonlyMap<string, Param> }) {
  const name = (key: string) =>
    key === "volume" ? "Volume" : key === "pan" ? "Pan" : (params.get(key)?.name ?? key);
  const groups = new Map<string, string[]>([["Automated", []], ["Track", ["volume", "pan"]]]);
  for (const { target } of row.track.lanes) groups.get("Automated")!.push(keyOf(target));
  for (const id of params.keys()) {
    const [first, second] = id.split(".");
    const slot = groupAt(row.track.effects, id) ?? title((first === "fx" ? second : first)!);
    groups.set(slot, [...(groups.get(slot) ?? []), id]);
  }
  const mine = groups.get("Automated")!;
  return (
    <select
      className="lane"
      aria-label="What to automate"
      title="What to automate. Touching a knob or a slider shows its automation too."
      value={row.key}
      onChange={(e) => {
        showLane(row.track.id, e.target.value);
        e.target.blur();
      }}
    >
      {[...groups].map(([label, keys]) => {
        const left = keys.filter((key) => label === "Automated" || !mine.includes(key));
        return left.length ? (
          <optgroup key={label} label={label}>
            {left.map((key) => (
              <option key={key} value={key}>
                {name(key)}
              </option>
            ))}
          </optgroup>
        ) : null;
      })}
    </select>
  );
}

function Switch() {
  const { automation: on } = prefs.use();
  return (
    <Press
      shape="automation"
      word="Automation"
      says={on ? "Back to the clips" : "Automation: draw how knobs, volume and pan move"}
      on={on}
      onClick={() => prefs.set({ automation: !on })}
    />
  );
}

function Tools({ state, children }: { state: SongState; children: ReactNode }) {
  const { knobs, row } = useRow(state);
  const { grid } = useSettings();
  // As if it were typed on the timeline, which knows what is chosen.
  const type = (key: string) => window.dispatchEvent(new KeyboardEvent("keydown", { key }));
  return (
    <div className="tools" role="toolbar" aria-label="Automation">
      <Switch />
      {row && <LanePicker row={row} params={knobs} />}
      <Snap says="Snap points to" options={GRIDS} value={grid} onChange={(grid) => set({ grid })} />
      <Press
        shape="point"
        word="Point"
        says="Add a point at the playhead"
        hotkey="Enter"
        disabled={!row}
        onClick={() => type("Enter")}
      />
      <Delete disabled={!row || dotOf(row) === undefined} onClick={() => type("Delete")} />
      <button
        type="button"
        className="quiet"
        title="Remove all of this automation"
        disabled={!row?.lane}
        onClick={() => row?.lane && attempt({ type: "lane.remove", lane: row.lane.id })}
      >
        Clear
      </button>
      {children}
    </div>
  );
}

function Status({ state }: { state: SongState }) {
  const { row } = useRow(state);
  if (!row) return null;
  const point = row.points[dotOf(row) ?? -1];
  const where = point ? ` at ${placeOf(state.info, point.at)}: ${row.scale.say(point.value)}` : "";
  return `${row.scale.name} of ${row.track.title}${where}`;
}

/** A control that is moved by hand leaves its automation without effect until this. */
function Back() {
  const taken = useSyncExternalStore(takenOver.subscribe, takenOver.get);
  if (!taken.size) return null;
  return (
    <Press
      shape="automation"
      says="Back to automation: something was moved by hand"
      className="back"
      onClick={backToLanes}
    />
  );
}

export const automation: Feature = {
  id: "automation",
  start() {
    // Touching a control shows what moves it, as in Live.
    hearTouches(showLane);
    follow(({ fresh }) => {
      if (fresh) forgetLanes();
    });
    followChoice();
  },
  parts: [{ place: "transport", Part: Back }],
  layer: {
    useOn: () => prefs.use().automation,
    useLayer,
    Switch,
    Tools,
    Status,
    hint: "Click to add a point. Double-click one to remove it. Drag the line to raise it.",
  },
  commands,
  guide,
};
