// Effects on a track, after its instrument and before its volume: links in the chain of its sound, each
// of which opens its knobs in place of the instrument.

import { Fragment, useEffect, useMemo, useRef } from "react";
import { Controls } from "../../../Group";
import { type Hand, Hands } from "../../../hands";
import { Switch } from "../../../Knob";
import { arrange } from "../../../layout";
import { attempt } from "../../actions";
import { Press } from "../../controls";
import { kindOf, paramsOf, settingsOf, titled } from "../../effects";
import type { Feature, News } from "../../feature";
import { EFFECTS } from "../../generated/effects";
import type { Effect, TrackInfo } from "../../generated/song";
import { realAt, valueAt } from "../../lanes";
import { openLink, useLink } from "../../links";
import { Menu } from "../../Menu";
import { takenOver, touch } from "../../player";
import { startReorder } from "../../reorder";
import { song } from "../../song";
import { placeNow, subscribe } from "../../useAt";
import { commands } from "./commands";
import { guide } from "./guide";
import "./effects.css";

function add(track: number, kind: (typeof EFFECTS)[number]) {
  const [made] = attempt({ type: "effect.add", track, effect: kind.id, params: settingsOf(kind) });
  if (made !== undefined) openLink(track, made);
}

const move = (effect: Effect | undefined, to: number) =>
  void (effect && attempt({ type: "effect.move", effect: effect.id, to }));

/** They follow the instrument in the order the sound goes through them. Dragging one moves it. */
function Links({ track }: { track: TrackInfo | undefined }) {
  const open = useLink(track);
  const list = useRef<HTMLDivElement>(null);
  // A new one may be past the edge.
  useEffect(() => {
    list.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [open]);
  if (!track) return null;
  const { effects } = track;
  return (
    <>
      <div
        className="effects"
        ref={list}
        role="group"
        aria-label="Effects, first to last"
        onPointerDown={(e) => startReorder(e, ".link", "across", (from, to) => move(effects[from], to))}
      >
        {titled(effects).map(([title, effect]) => (
          <Fragment key={effect.id}>
            <span className="arrow" aria-hidden>
              ›
            </span>
            <button
              type="button"
              className={effect.on && kindOf(effect) ? "link" : "link off"}
              aria-pressed={effect.id === open}
              title={effect.on ? "Click to edit, drag to reorder" : "Off. Click to edit, drag to reorder"}
              onClick={() => openLink(track.id, effect.id)}
            >
              {title}
            </button>
          </Fragment>
        ))}
      </div>
      <Menu says="Add an effect to this track" word="Effect">
        {EFFECTS.map((kind) => (
          <button key={kind.id} type="button" onClick={() => add(track.id, kind)}>
            {kind.name}
          </button>
        ))}
      </Menu>
    </>
  );
}

/** The track that has an effect, and the effect, as they are now. */
function find(id: number): { track: TrackInfo; effect: Effect } | undefined {
  for (const track of song.get()?.info.tracks ?? []) {
    const effect = track.effects.find((e) => e.id === id);
    if (effect) return { track, effect };
  }
  return undefined;
}

/** Has the knobs turn an effect of the song, and not the synth. */
function handOf(id: number): Hand {
  let begun = false;
  const name = (param: string) => param.split(".").slice(2).join(".");
  const set = (param: string, value: number, join: boolean) => {
    const its = name(param);
    const to = its === "on" ? { on: value >= 0.5, params: {} } : { params: { [its]: value } };
    attempt({ type: "effect.set", effect: id, ...to }, join);
  };
  const beginEdit = (param: string) => {
    begun = false;
    const track = find(id)?.track;
    if (track) touch(track.id, `${id}/${name(param)}`);
  };
  return {
    beginEdit,
    edit(param, value) {
      set(param, value, begun);
      begun = true;
    },
    endEdit: () => void (begun = false),
    editOnce(param, value) {
      beginEdit(param);
      set(param, value, false);
    },
    live: {
      subscribe(listener) {
        const stops = [subscribe(listener), takenOver.subscribe(listener)];
        return () => {
          for (const stop of stops) stop();
        };
      },
      get(param) {
        const { track, effect } = find(id) ?? {};
        const its = name(param);
        const lane = track?.lanes.find(({ target: t }) => t.kind === "effect" && t.effect === id && t.param === its);
        if (!effect || !lane || takenOver.get().has(lane.id)) return undefined;
        const described = paramsOf(effect).find((p) => p.id === param);
        const at = valueAt(lane.points, placeNow());
        return at === undefined || !described ? undefined : realAt(described, at);
      },
    },
  };
}

/** What the open effect has to set. */
function Panel({ track }: { track: TrackInfo | undefined }) {
  const open = useLink(track);
  const hand = useMemo(() => handOf(open ?? 0), [open]);
  if (!track || open === undefined) return null;
  const place = track.effects.findIndex((e) => e.id === open);
  const [title, effect] = titled(track.effects)[place]!;
  const kind = kindOf(effect);
  const params = new Map(paramsOf(effect).map((p) => [p.id, p]));
  const on = params.get(`fx.${kind?.id}.on`);
  const remove = () => {
    attempt({ type: "effect.remove", effect: open });
    openLink(track.id, (track.effects[place + 1] ?? track.effects[place - 1])?.id);
  };
  return (
    <Hands value={hand}>
      <section key={open} className={effect.on ? "effect module" : "effect module off"} aria-label={title}>
        <div className="head">
          <h2>{title}</h2>
          {on && <Switch param={on} label="" />}
          <div className="acts">
            <Press shape="up" says={`Move ${title} earlier`} disabled={!place} onClick={() => move(effect, place - 1)} />
            <Press
              shape="down"
              says={`Move ${title} later`}
              disabled={place === track.effects.length - 1}
              onClick={() => move(effect, place + 1)}
            />
            <Press shape="remove" says={`Remove ${title}`} onClick={remove} />
          </div>
        </div>
        {kind ? (
          <div className="groups">
            {arrange(`fx.${kind.id}`, kind.name, params, []).map((group) => (
              <Controls key={group.title} group={group} />
            ))}
          </div>
        ) : (
          <p>This version of Tern does not have this effect. The song keeps it, and the sound goes past it unchanged.</p>
        )}
      </section>
    </Hands>
  );
}

const encoder = new TextEncoder();

/** What the player has to hear of, and which knobs were turned. */
function changed(now: TrackInfo, was: TrackInfo): News | undefined {
  const text = JSON.stringify(now.effects);
  if (text === JSON.stringify(was.effects)) return undefined;
  const moved = now.effects.flatMap((effect) => {
    const old = was.effects.find((e) => e.id === effect.id);
    const before = new Map((old ? paramsOf(old) : []).map((p) => [p.id, p.value]));
    const turned = old ? paramsOf(effect).filter((p) => p.value !== before.get(p.id)) : [];
    return turned.map((p) => `${effect.id}/${p.id.split(".").slice(2).join(".")}`);
  });
  // A recording of the track is of what goes into them.
  return { what: "effects", bytes: encoder.encode(text), sound: false, moved };
}

export const effects: Feature = {
  id: "effects",
  parts: [
    { place: "chain", Part: Links },
    { place: "link", Part: Panel },
  ],
  changed,
  commands,
  guide,
};
