import {
  describe,
  finite,
  inBeats,
  LONGEST,
  offNote,
  pick,
  plain,
  real,
  type Setting,
  ticks,
} from "../../asking";
import { knobNamed } from "../../effects";
import type { Commands, Doing } from "../../feature";
import type { Point, TrackInfo } from "../../generated/song";
import { keyOf, LOUDEST, panAt, QUIETEST, realAt, targetOf, travelOf, volumeAt } from "../../lanes";
import { edit } from "../../song";

export const commands: Commands = {
  track: {
    /** Has "volume", "pan", a parameter or an effect's go from point to point, in place of any automation it has.
     * With an empty list it has none, and without one nothing changes. Returns the points there are. */
    async automate(
      { track, now }: Doing,
      target: string,
      points?: readonly (readonly [beat: number, value: Setting])[],
    ) {
      let along: (value: Setting) => number;
      let back: (value: number) => Setting;
      let note = {};
      let key = target;
      const ofEffect = knobNamed(track.effects, target);
      if (target === "volume") {
        along = (v) => (finite(v, "volume", QUIETEST, LOUDEST) - QUIETEST) / (LOUDEST - QUIETEST);
        back = volumeAt;
      } else if (target === "pan") {
        along = (v) => (finite(v, "pan", -1, 1) + 1) / 2;
        back = panAt;
      } else {
        const described = ofEffect ? undefined : await describe(track.id);
        const param = ofEffect?.param ?? pick(described!, target);
        const at = (v: number) => realAt(param, v);
        along = (v) => travelOf(param, real(param, v));
        back = (v) => plain({ ...param, value: param.choices.length ? Math.round(at(v)) : at(v) });
        if (described) note = offNote(described.params, [target]);
        else if (!ofEffect!.effect.on && !target.endsWith(".on")) note = { note: "not heard while this effect is off" };
        key = ofEffect?.key ?? target;
      }
      const its = ({ lanes }: TrackInfo) => lanes.find((l) => keyOf(l.target) === key);
      const said = () => {
        const rounded = (v: Setting) => (typeof v === "number" ? Math.round(v * 100) / 100 : v);
        const there = its(now())?.points ?? [];
        return { points: there.map((p) => [inBeats(p.at), rounded(back(p.value))]), ...note };
      };
      if (!points) return said();
      const made: Point[] = points.map(([at, value]) => ({
        at: ticks(at, "a point's time"),
        value: along(value),
      }));
      const lane = its(track);
      if (lane) edit({ type: "lane.draw", lane: lane.id, start: 0, end: LONGEST, points: made });
      else if (made.length) {
        edit({ type: "lane.add", track: track.id, target: targetOf(key), points: made });
      }
      return said();
    },
  },
};
