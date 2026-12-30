import type { Guide } from "../../guide.ts";

export const guide: Guide = {
  track: "variant(name) variants() use(name) keep(name)",
  within: {
    sound: `To try another way without losing this one, make a variation. A track has up to eight:

  await lead.variant("darker")                                    // a copy, which the track plays from now on
  await lead.set("filter1.cutoff", 300)
  await lead.use("A")                                             // back to the first, which is called A
  await lead.variants()                                           // [{ name, preset, inUse }]
  await lead.keep("darker")                                       // drops the others; tern.undo() brings them back

Everything that is done to the track is done to the one in use, and analyze() and compare() measure that
one. Notes, automation, volume and pan are the track's. This browser keeps the variations with the song:
an export or a link has only the one in use. matchLoudness() has people hear them as loud as each other,
and says how loud each is; it changes nothing that is exported or measured.`,
  },
};
