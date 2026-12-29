// Work on a whole song that a worker does, faster than it plays. See bouncer.js.

type FromBouncer = { progress: number } | { error: string } | { done: unknown };

export type Bounced = {
  wav: { wav: Blob; warnings: string; peak: number };
  /** `report` is a `MixReport` of crates/measure. */
  measure: { report: Measured; warnings: string };
};
export type Measured = {
  seconds: number;
  peakDb: number | null;
  loudness: number | null;
  loudest: number | null;
  bands: Record<"sub" | "low" | "mid" | "high" | "air", number | null>;
  brightnessHz: number | null;
  widthPercent: number;
  dc: number;
  pitchHz: number | null;
  /** In beats. */
  clicks: number[];
  /** One for each bar. */
  partsDb: (number | null)[];
  partsHz: (number | null)[];
};

/** Samples a second in a WAV file, which `tern-studio render` makes too unless told otherwise. */
const RATE = 48_000;

/** Plays a song file into something. With `alone`, its one track is heard even if it is muted. */
export async function bounce<K extends keyof Bounced>(
  into: K,
  song: Uint8Array,
  { alone = false, progress = (_: number) => {}, signal = undefined as AbortSignal | undefined } = {},
): Promise<Bounced[K]> {
  const worker = new Worker("./bouncer.js");
  try {
    return await new Promise((resolve, reject) => {
      signal?.addEventListener("abort", () => reject(new Error("Stopped.")));
      worker.onerror = (e) => reject(new Error(e.message || "part of the page is missing"));
      worker.onmessage = ({ data }: MessageEvent<FromBouncer>) => {
        if ("progress" in data) progress(data.progress);
        else if ("error" in data) reject(new Error(data.error));
        else resolve(data.done as Bounced[K]);
      };
      worker.postMessage({ song, rate: RATE, into, alone }, [song.buffer]);
    });
  } finally {
    worker.terminate();
  }
}
