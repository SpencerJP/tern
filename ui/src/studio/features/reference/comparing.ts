// How near a track is to a recording, in numbers.

import { lines, say, tenth, to, whole } from "../../analysis";
import { bounce, type Compared, type Detail } from "../../bouncing";
import { partOf, type Reference } from "./references";

export async function loudnessOfReference(reference: Reference): Promise<number | null> {
  const { mix } = await bounce("hear", undefined, { reference: await partOf(reference) });
  return mix.loudness;
}

/** The detector is wrong for about one single sound in twenty. */
const MIXED =
  "the reference may be a mix of several sounds, and then the score means little: choose a part where the sound is alone";

/** Measures the part of a reference that counts. */
export async function analyzeReference(reference: Reference) {
  const { mix, sound, mixed } = await bounce("hear", undefined, { reference: await partOf(reference) });
  return {
    ...say(mix),
    attackMs: whole(sound.attack_ms),
    lengthMs: whole(sound.length_ms),
    secondsDb: mix.partsDb.map(whole),
    secondsHz: mix.partsHz.map(whole),
    warnings: mix.peakDb === null ? ["silent"] : mixed ? [MIXED] : [],
  };
}

/** What can be heard of how a sound differs from the reference, the most telling first. */
function differences(found: Compared): string[] {
  const { pitch_semitones: pitch, brightness_percent: brightness, level_db: level } = found;
  const says: string[] = [];
  /** Says by how much, if it is enough to be heard. */
  const by = (value: number | null, least: number, places: number, say: (much: number) => string) => {
    if (value !== null && Math.abs(value) >= least) says.push(say(to(places)(Math.abs(value))!));
  };
  // For a thick or short sound the measured pitch is off by more than a few cents.
  by(pitch, 0.3, 1, (n) => {
    const same = n >= 1 ? ", so compare the same note" : "";
    return `${n} semitone${n === 1 ? "" : "s"} ${pitch! > 0 ? "higher" : "lower"}${same}`;
  });
  by(brightness, 3, 0, (n) => `${n}% ${brightness! > 0 ? "brighter" : "darker"}`);
  by(found.attack_ms, 3, 0, (n) => `the attack is ${n} ms ${found.attack_ms > 0 ? "slower" : "faster"}`);
  by(found.length_ms, 30, 0, (n) => `rings ${n} ms ${found.length_ms > 0 ? "longer" : "shorter"}`);
  by(found.width_percent, 5, 0, (n) => `${n}% ${found.width_percent > 0 ? "wider" : "narrower"}`);
  by(level, 1, 0, (n) => `${n} dB ${level! > 0 ? "louder" : "quieter"}, which the score leaves out`);
  return says;
}

/** `[seconds, dB in the first band, in the second…]` */
const row = ({ from, db }: Detail["rows"][number]) => [to(2)(from), ...db.map(whole)];

export type Comparison = Awaited<ReturnType<typeof compare>>;

/** How near a song of one track is to a reference. Both count from where they start, for as long as the
 * reference lasts. */
export async function compare(song: Uint8Array, reference: Reference, detail = false) {
  const part = await partOf(reference);
  const made = await bounce("compare", song, { alone: true, reference: part });
  const { comparison: found, silent, mixed } = made;
  const warnings = lines(made.warnings);
  if (silent) warnings.push("the track is silent");
  if (mixed) warnings.push(MIXED);
  return {
    score: tenth(found.score)!,
    differences: silent ? [] : differences(found),
    spectrumDb: tenth(found.spectrum_db),
    outlineDb: tenth(found.outline_db),
    pitchSemitones: to(2)(found.pitch_semitones),
    brightnessPercent: whole(found.brightness_percent),
    attackMs: whole(found.attack_ms),
    lengthMs: whole(found.length_ms),
    widthPercent: whole(found.width_percent),
    levelDb: tenth(found.level_db),
    ...(detail && { detail: { upToHz: made.detail.hz.map(whole), db: made.detail.rows.map(row) } }),
    warnings,
  };
}
