// How a module's controls are arranged. Nothing here is needed for a control to appear: whatever no
// group names goes in one of its own, so a new parameter or module is never hidden.

import type { IconName } from "./Icon";
import type { Param, Route } from "./connection";

/** `names` shortens a label its group already says. An empty one shows no label. */
type Plan = { title: string; icon?: IconName; ids: string[]; names?: Record<string, string> };
export type Group = {
  title: string;
  icon: IconName | undefined;
  members: { param: Param; label: string }[];
};

const TUNING: Plan = { title: "Tuning", icon: "tuning", ids: ["octave", "semi", "fine", "pitch"] };
const PHASE: Plan = {
  title: "Phase",
  icon: "phase",
  ids: ["phase", "random"],
  names: { phase: "Start", random: "Random" },
};
const OUTPUT: Plan = { title: "Output", icon: "output", ids: ["level", "mix", "pan", "gain", "route"] };
const FILTER: Plan[] = [
  { title: "Type", icon: "filter", ids: ["type"], names: { type: "" } },
  { title: "Tone", icon: "wave", ids: ["cutoff", "resonance", "drive", "character"] },
  OUTPUT,
];
const freq = (band: string) => ({ [`${band}.frequency`]: "Freq", [`${band}.gain`]: "Gain" });

const PLANS: Record<string, Plan[]> = {
  osc: [
    {
      title: "Wave",
      icon: "wave",
      ids: ["type", "basic.shape", "wt.table", "wt.position"],
      names: { type: "", "basic.shape": "", "wt.table": "" },
    },
    TUNING,
    OUTPUT,
    {
      title: "Unison",
      icon: "unison",
      ids: ["unison", "detune", "blend", "width"],
      names: { unison: "Voices" },
    },
    PHASE,
    {
      title: "Warp",
      icon: "warp",
      ids: ["warp", "warp.amount", "warp.from"],
      names: { warp: "", "warp.amount": "Amount", "warp.from": "From" },
    },
  ],
  sub: [{ title: "Wave", icon: "wave", ids: ["shape"], names: { shape: "" } }, TUNING, PHASE, OUTPUT],
  noise: [
    { title: "Wave", icon: "wave", ids: ["type", "tune", "track", "oneshot"], names: { type: "" } },
    PHASE,
    OUTPUT,
  ],
  master: [
    OUTPUT,
    { title: "Voices", icon: "unison", ids: ["glide", "mode", "velocity"], names: { mode: "" } },
    { title: "Filter routing", icon: "filter", ids: ["routing"], names: { routing: "" } },
    { title: "Pitch bend", icon: "tuning", ids: ["bend_up", "bend_down"], names: { bend_up: "Up", bend_down: "Down" } },
  ],
  filter: FILTER,
  "fx.filter": FILTER,
  "fx.compressor": [
    { title: "Level", icon: "output", ids: ["mix", "threshold", "ratio", "attack", "release", "makeup"] },
    { title: "Bands", icon: "filter", ids: ["multiband", "low", "mid", "high"] },
  ],
  "fx.delay": [
    { title: "Time", icon: "time", ids: ["sync", "time", "division", "split", "time_r", "division_r"], names: { division: "", division_r: "R" } },
    { title: "Echoes", icon: "wave", ids: ["feedback", "tone", "pingpong"] },
    OUTPUT,
  ],
  env: [
    { title: "Stages", icon: "time", ids: ["delay", "attack", "hold", "decay", "sustain", "release"] },
    {
      title: "Curves",
      icon: "warp",
      ids: ["attack_curve", "decay_curve", "release_curve"],
      names: { attack_curve: "Attack", decay_curve: "Decay", release_curve: "Release" },
    },
  ],
  lfo: [
    { title: "Shape", icon: "wave", ids: ["shape"], names: { shape: "" } },
    { title: "Speed", icon: "time", ids: ["sync", "rate", "division", "smooth"], names: { division: "" } },
    { title: "Start", icon: "phase", ids: ["phase", "mode"], names: { mode: "" } },
  ],
  "fx.eq": [
    {
      title: "Low",
      icon: "low",
      ids: ["low.type", "low.frequency", "low.gain", "low.q"],
      names: { ...freq("low"), "low.type": "", "low.q": "Q" },
    },
    {
      title: "Mid",
      icon: "mid",
      ids: ["mid.frequency", "mid.gain", "mid.q"],
      names: { ...freq("mid"), "mid.q": "Q" },
    },
    {
      title: "High",
      icon: "high",
      ids: ["high.type", "high.frequency", "high.gain", "high.q"],
      names: { ...freq("high"), "high.type": "", "high.q": "Q" },
    },
    OUTPUT,
  ],
};

/** Controls that do nothing while another one in the same module has the wrong value. */
type Condition = [string, (value: number) => boolean];
const WHEN: Record<string, Condition | Condition[]> = {
  "basic.shape": ["type", (v) => v === 0],
  "wt.table": ["type", (v) => v === 1],
  "wt.position": ["type", (v) => v !== 0],
  rate: ["sync", (v) => v < 0.5],
  time: ["sync", (v) => v < 0.5],
  division: ["sync", (v) => v >= 0.5],
  // The compressor's attack is fixed while it is multiband.
  attack: ["multiband", (v) => v < 0.5],
  // A pass takes no gain.
  "low.gain": ["low.type", (v) => Math.round(v) !== 1],
  "high.gain": ["high.type", (v) => Math.round(v) !== 1],
  // Only FM, AM and RM take a modulator.
  "warp.from": ["warp", (v) => v >= 6.5],
  cutoff: ["filter", (v) => v >= 0.5],
  morph: ["filter", (v) => v >= 0.5],
  resonance: ["filter", (v) => v >= 0.5],
  time_r: [
    ["split", (v) => v >= 0.5],
    ["sync", (v) => v < 0.5],
  ],
  division_r: [
    ["split", (v) => v >= 0.5],
    ["sync", (v) => v >= 0.5],
  ],
  low: ["multiband", (v) => v >= 0.5],
  mid: ["multiband", (v) => v >= 0.5],
  high: ["multiband", (v) => v >= 0.5],
};

/** "lfo1" is "LFO 1" and "modwheel" is "Mod wheel". */
export const title = (slot: string) =>
  slot
    .replace(/^modwheel$/, "mod wheel")
    .replace(/^lfo/, "LFO")
    .replace(/^./, (c) => c.toUpperCase())
    .replace(/(\d+)$/, " $1");

/** The controls of the module `slot`, called `name` in its parameters' names, in their groups. */
export function arrange(
  slot: string,
  name: string,
  params: ReadonlyMap<string, Param>,
  routes: readonly Route[],
): Group[] {
  const left = new Map<string, Param>();
  for (const param of params.values()) {
    if (!param.id.startsWith(`${slot}.`)) continue;
    const id = param.id.slice(slot.length + 1);
    // The switch sits beside the module's name.
    if (id === "on") continue;
    const when = WHEN[id] ?? [];
    const conditions = typeof when[0] === "string" ? [when as Condition] : (when as Condition[]);
    const idle = conditions.some(([other, works]) => {
      const decides = params.get(`${slot}.${other}`);
      return decides !== undefined && !works(decides.value);
    });
    // A control something still moves stays in view, so that the route can be seen and removed.
    if (idle && !routes.some((r) => r.dst === param.id)) continue;
    left.set(id, param);
  }
  const plans = PLANS[slot] ?? PLANS[slot.replace(/\d+$/, "")] ?? [];
  const label = (param: Param) => param.name.slice(name.length + 1);
  const groups: Group[] = plans.map(({ title, icon, ids, names }) => ({
    title,
    icon,
    members: ids.flatMap((id) => {
      const param = left.get(id);
      left.delete(id);
      return param ? [{ param, label: names?.[id] ?? label(param) }] : [];
    }),
  }));
  const rest = [...left.values()].map((param) => ({ param, label: label(param) }));
  groups.push({ title: plans.length ? "More" : "", icon: undefined, members: rest });
  return groups.filter((g) => g.members.length);
}
