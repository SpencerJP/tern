// What a song or a track sounds like, in numbers, for those who cannot hear it.

import { bounce, type Measured } from "./bouncing";
import { nameOf } from "./draw";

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

function say(measured: Measured, warnings: string[]) {
  const { peakDb, dc, bands } = measured;
  if (peakDb === null) warnings.push("silent");
  else if (peakDb > 0) {
    const over = (Math.ceil(peakDb * 10) / 10).toFixed(1);
    warnings.push(`goes ${over} dB over full scale, and will distort: turn it down by more than that`);
  }
  if (dc > 0.02) warnings.push(`the wave is off its middle by ${dc.toFixed(3)}`);
  const [tenth, whole] = [to(1), to(0)];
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
    barsDb: measured.partsDb.map(whole),
    barsHz: measured.partsHz.map(whole),
    warnings,
  };
}

/** `song` is a song file. With `alone`, its one track is heard even if it is muted. */
export async function analyze(song: Uint8Array, alone = false) {
  const { report, warnings } = await bounce("measure", song, { alone });
  return say(report, warnings ? warnings.split("\n") : []);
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
