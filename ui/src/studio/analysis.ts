// What a song or a track sounds like, in numbers, for those who cannot hear it, and how near it is to
// a recording.

import { bounce, type Compared, type Detail, type Measured } from "./bouncing";
import { nameOf } from "./draw";
import { partOf, type Reference } from "./references";

/** `C#2 +12` is 12 cents above C#2. */
function pitchSaid(hz: number | null): string | null {
  if (hz === null) return null;
  const note = 69 + 12 * Math.log2(hz / 440);
  const nearest = Math.round(note);
  if (nearest < 0 || nearest > 127) return null;
  const cents = Math.round((note - nearest) * 100);
  return cents ? `${nameOf(nearest)} ${cents > 0 ? "+" : ""}${cents}` : nameOf(nearest);
}

const to = (places: number) => (value: number | null) =>
  value === null ? null : Math.round(value * 10 ** places) / 10 ** places;

const [tenth, whole] = [to(1), to(0)];

function say(measured: Measured) {
  const { peakDb, bands } = measured;
  return {
    seconds: tenth(measured.seconds),
    peakDb: tenth(peakDb),
    loudness: tenth(measured.loudness),
    loudest: tenth(measured.loudest),
    bands: {
      sub: tenth(bands.sub),
      low: tenth(bands.low),
      mid: tenth(bands.mid),
      high: tenth(bands.high),
      air: tenth(bands.air),
    },
    brightnessHz: whole(measured.brightnessHz),
    widthPercent: whole(measured.widthPercent),
    pitch: pitchSaid(measured.pitchHz),
    clicks: measured.clicks.map(to(2)),
  };
}

/** Higher than any ID that a song has got to: tracks, clips and notes share them. */
const UNUSED = 2 ** 31;

/** Notes from a song's start, in ticks. */
export type Played = { at: number; length: number; note: number; velocity: number };

/** A song file of one track, with these notes in place of its own. */
export function withNotes(file: string, played: readonly Played[]): Uint8Array {
  const notes = played.map((n, i) => ({ id: UNUSED + i + 1, ...n }));
  const length = Math.max(1, ...notes.map((n) => n.at + n.length));
  const all = JSON.parse(file) as { song: { tracks: { clips: unknown }[] } };
  all.song.tracks[0]!.clips = [
    { id: UNUSED, at: 0, length, content: { kind: "notes", loop: length, notes } },
  ];
  return new TextEncoder().encode(JSON.stringify(all));
}

/** As a song file of one track, with no more than so many ticks from where its first clip starts. */
function beginning(file: string, most: number): Uint8Array {
  type Clip = { at: number; length: number };
  const all = JSON.parse(file) as { song: { tracks: { clips?: Clip[] }[] } };
  const [track] = all.song.tracks;
  const clips = track!.clips ?? [];
  const end = Math.min(...clips.map((c) => c.at)) + most;
  const kept = clips.filter((c) => c.at < end);
  track!.clips = kept.map((c) => ({ ...c, length: Math.min(c.length, end - c.at) }));
  return new TextEncoder().encode(JSON.stringify(all));
}

/** Enough to tell how loud a sound is beside another with the same notes: 64 beats. */
const ENOUGH = 61_440;

/** Two beats of C3, for a track with nothing to play. */
const NOTE: Played = { at: 0, length: 1920, note: 48, velocity: 0.8 };

/** How loud a track is by itself in its first 64 beats, in LUFS, or null if it is silent. `file` is a
 * song file of one track. */
export async function loudnessOf(file: string): Promise<number | null> {
  const made = async (song: Uint8Array) => {
    const { report } = await bounce("measure", song, { alone: true });
    return report.loudness;
  };
  return (await made(beginning(file, ENOUGH))) ?? made(withNotes(file, [NOTE]));
}

export async function loudnessOfReference(reference: Reference): Promise<number | null> {
  const { mix } = await bounce("hear", undefined, { reference: await partOf(reference) });
  return mix.loudness;
}

/** `song` is a song file. With `alone`, its one track is heard even if it is muted. */
export async function analyze(song: Uint8Array, alone = false) {
  const { report, warnings: said } = await bounce("measure", song, { alone });
  const warnings = lines(said);
  const { peakDb, dc } = report;
  if (peakDb === null) warnings.push("silent");
  else if (peakDb > 0) {
    const over = (Math.ceil(peakDb * 10) / 10).toFixed(1);
    warnings.push(`goes ${over} dB over full scale, and will distort: turn it down by more than that`);
  }
  if (dc > 0.02) warnings.push(`the wave is off its middle by ${dc.toFixed(3)}`);
  return {
    ...say(report),
    barsDb: report.partsDb.map(whole),
    barsHz: report.partsHz.map(whole),
    warnings,
  };
}

const lines = (said: string) => (said ? said.split("\n") : []);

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

/** Does some things at a time, and gives their results in order. */
export async function together<T, R>(all: readonly T[], act: (one: T) => Promise<R>): Promise<R[]> {
  const made: R[] = [];
  let next = 0;
  const work = async () => {
    while (next < all.length) {
      const at = next++;
      made[at] = await act(all[at]!);
    }
  };
  // Each takes a thread, and the memory of a synth or more.
  const lines = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
  await Promise.all(Array.from({ length: lines }, work));
  return made;
}
