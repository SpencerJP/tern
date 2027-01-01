// What a track's effects are, for whatever shows, automates or names them. The song keeps only what was
// set, and the rest is as the engine describes it.

import type { ParamInfo } from "../generated/protocol";
import { EFFECTS } from "./generated/effects";
import type { Effect } from "./generated/song";

const kinds = new Map(EFFECTS.map((kind) => [kind.id, kind]));

/** Nothing for one that this version does not have. */
export const kindOf = (effect: Effect) => (effect.kind === "fx" ? kinds.get(effect.effect ?? "") : undefined);

/** As the song has it. One from a later version may have no more than its kind. */
const wordOf = (effect: Effect) => effect.effect ?? effect.kind;

/** Each with a number after the first of its kind, such as "compressor" and "compressor 2". */
function numbered(effects: readonly Effect[], word: (effect: Effect) => string): [name: string, effect: Effect][] {
  const seen = new Map<string, number>();
  return effects.map((effect) => {
    const name = word(effect);
    const count = (seen.get(name) ?? 0) + 1;
    seen.set(name, count);
    return [count > 1 ? `${name} ${count}` : name, effect];
  });
}

/** What the page calls them. */
export const titled = (effects: readonly Effect[]) => numbered(effects, (e) => kindOf(e)?.name ?? wordOf(e));
/** What commands call them. */
export const named = (effects: readonly Effect[]) => numbered(effects, wordOf);

/** Its parameter, called as in the synth, such as `fx.compressor.threshold`. */
const last = (param: ParamInfo, effect: Effect) => param.id.slice(`fx.${effect.effect}.`.length);

/** All it has, as they are set. */
export const paramsOf = (effect: Effect): ParamInfo[] =>
  (kindOf(effect)?.params ?? []).map((param) => {
    const id = last(param, effect);
    const value = id === "on" ? Number(effect.on) : (effect.params?.[id] ?? param.default);
    // Nothing in a synth can move them.
    return { ...param, value: Math.max(param.min, Math.min(param.max, value)), modulatable: false };
  });

/** What a new one is given: every setting, so that the song stays as it was if what they are at first is
 * ever changed. */
export const settingsOf = (kind: (typeof EFFECTS)[number]) =>
  Object.fromEntries(kind.params.slice(1).map((p) => [p.id.slice(`fx.${kind.id}.`.length), p.default]));

/** What can be automated, by the key of its lane, and named to tell it from the synth's. */
export const knobsAlong = (effects: readonly Effect[]): [key: string, param: ParamInfo][] =>
  titled(effects).flatMap(([title, effect]) =>
    paramsOf(effect).map((param): [string, ParamInfo] => {
      const label = param.name.slice(kindOf(effect)!.name.length);
      return [`${effect.id}/${last(param, effect)}`, { ...param, name: `Effects: ${title}${label}` }];
    }),
  );

export const paramAt = (effects: readonly Effect[], key: string) =>
  key.includes("/") ? knobsAlong(effects).find(([its]) => its === key)?.[1] : undefined;

/** The heading for what can be automated of one. */
export function groupAt(effects: readonly Effect[], key: string): string | undefined {
  const found = titled(effects).find(([, effect]) => key.startsWith(`${effect.id}/`));
  return found && `Effects: ${found[0]}`;
}

/** One of their parameters as commands call it, such as "compressor 2.threshold". */
export function knobNamed(effects: readonly Effect[], name: string) {
  const dot = name.indexOf(".");
  const effect = named(effects).find(([its]) => its === name.slice(0, dot).toLowerCase())?.[1];
  const id = name.slice(dot + 1);
  const param = effect && paramsOf(effect).find((p) => last(p, effect) === id);
  return param && { effect, param, key: `${effect.id}/${id}` };
}

/** The other way round. What is no effect's stays as it is. */
export function nameOfKey(effects: readonly Effect[], key: string): string {
  const [id, param] = key.split("/");
  const found = param && named(effects).find(([, effect]) => effect.id === Number(id));
  return found ? `${found[0]}.${param}` : key;
}
