import { plain, quoted, real, type Setting } from "../../asking";
import { kindOf, named, paramsOf, settingsOf } from "../../effects";
import type { Commands, Doing } from "../../feature";
import { EFFECTS } from "../../generated/effects";
import type { Effect, TrackInfo } from "../../generated/song";
import type { ParamInfo } from "../../../generated/protocol";
import { edit } from "../../song";

/** Without the "fx.compressor." */
const short = (param: ParamInfo) => param.id.split(".").slice(2).join(".");

const settings = (effect: Effect) => Object.fromEntries(paramsOf(effect).map((p) => [short(p), plain(p)]));

const said = ({ effects }: TrackInfo) =>
  named(effects).map(([name, effect]) => ({ effect: name, ...(kindOf(effect) ? settings(effect) : { unknown: true }) }));

/** The one with a name, such as "compressor 2". */
const find = ({ effects }: TrackInfo, name: string) =>
  named(effects).find(([its]) => its === String(name).trim().toLowerCase())?.[1];

function must(track: TrackInfo, name: string): Effect {
  const found = find(track, name);
  if (found) return found;
  const names = named(track.effects).map(([its]) => its);
  throw new Error(`this track has no effect "${name}": ${names.length ? `it has ${quoted(names)}` : "it has none"}`);
}

/** What to set, as the song keeps it. */
function wanted(effect: string, to: Record<string, Setting>) {
  const params = EFFECTS.find((kind) => kind.id === effect)!.params;
  const all = Object.entries(to).map(([id, value]): [string, number] => {
    const param = params.find((p) => short(p) === id);
    if (!param) throw new Error(`${effect} has no "${id}": it has ${quoted(params.map(short))}`);
    return [id, real({ ...param, id: `${effect}.${id}` }, value)];
  });
  const { on, ...rest } = Object.fromEntries(all);
  return { params: rest, on: on === undefined ? undefined : on >= 0.5 };
}

export const commands: Commands = {
  track: {
    /** What its effects are, in the order the sound goes through them. With a list of their names, they
     * are put in that order. */
    effects({ track, now }: Doing, order?: readonly string[]) {
      if (order !== undefined) {
        if (!Array.isArray(order)) throw new Error("the order must be a list of names of effects");
        const ids = order.map((name) => must(track, name).id);
        if (new Set(ids).size !== track.effects.length || ids.length !== track.effects.length) {
          throw new Error(`name each of them once: ${quoted(named(track.effects).map(([name]) => name))}`);
        }
        let joined = false;
        for (const [to, effect] of ids.entries()) {
          if (now().effects[to]?.id === effect) continue;
          edit({ type: "effect.move", effect, to }, joined);
          joined = true;
        }
      }
      return said(now());
    },

    /** Sets some of an effect's knobs, and adds it at the end if the track has none of that name. */
    effect({ track, now }: Doing, name: string, to: Record<string, Setting> = {}) {
      const word = String(name).trim().toLowerCase();
      const there = find(track, word);
      const [, kind = ""] = /^(.*?)(?: \d+)?$/.exec(word)!;
      if (there ? !kindOf(there) : !EFFECTS.some((e) => e.id === kind)) {
        throw new Error(`there is no effect "${name}": there is ${quoted(EFFECTS.map((e) => e.id))}`);
      }
      const { params, on } = wanted(kind, to);
      const set = on === undefined ? {} : { on };
      let id = there?.id;
      if (id === undefined) {
        // Or it would be there under another name than was asked for.
        const next = named([...track.effects, { id: 0, kind: "fx", effect: kind, on: true, params: {} }]).at(-1)![0];
        if (next !== word) throw new Error(`the next ${kind} of this track is "${next}", not "${name}"`);
        [id] = edit({ type: "effect.add", track: track.id, effect: kind, params: { ...settingsOf(EFFECTS.find((e) => e.id === kind)!), ...params } });
        if (on === false) edit({ type: "effect.set", effect: id!, params: {}, on }, true);
      } else if (Object.keys(to).length) {
        edit({ type: "effect.set", effect: id, params, ...set });
      }
      const all = said(now());
      return all[now().effects.findIndex((e) => e.id === id)];
    },

    removeEffect({ track, now }: Doing, name: string) {
      edit({ type: "effect.remove", effect: must(track, name).id });
      return said(now());
    },
  },
};
