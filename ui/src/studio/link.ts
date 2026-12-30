// Links with a whole song in them, after the #, which browsers do not send to anyone. Whoever opens
// one gets a song of their own.

/** Longer ones are cut short by some programs that people send links with. */
const LONGEST = 30_000;
/** As much as is read from a file. A small link can hold a great deal of nothing. */
const LARGEST = 1 << 26;

const through = (bytes: BlobPart, by: CompressionStream | DecompressionStream) =>
  new Blob([bytes]).stream().pipeThrough(by);

/** `song` is a song file. */
export async function linkTo(name: string, song: Uint8Array<ArrayBuffer>): Promise<string> {
  const packed = await new Response(through(song, new CompressionStream("deflate-raw"))).bytes();
  let text = "";
  for (const byte of packed) text += String.fromCharCode(byte);
  const safe = btoa(text).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
  if (safe.length > LONGEST) {
    const size = Math.round(safe.length / 1000);
    throw new Error(
      `this song is too large for a link (${size},000 characters), likely for its wavetables or recordings: export a song file`,
    );
  }
  const { origin, pathname } = location;
  return `${origin}${pathname}#${new URLSearchParams({ name, song: safe })}`;
}

/** The song in a link's part after the #, if it has one. Throws if that is damaged. */
export async function songIn(hash: string): Promise<File | undefined> {
  const said = new URLSearchParams(hash.replace(/^#/, ""));
  const song = said.get("song");
  if (!song) return undefined;
  const parts: BlobPart[] = [];
  try {
    const text = atob(song.replaceAll("-", "+").replaceAll("_", "/"));
    const packed = Uint8Array.from(text, (c) => c.charCodeAt(0));
    let size = 0;
    const reader = through(packed, new DecompressionStream("deflate-raw")).getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.length;
      if (size > LARGEST) throw new Error("too large");
      parts.push(value);
    }
  } catch {
    throw new Error("the song in this link is damaged: it may have been cut short");
  }
  return new File(parts, `${said.get("name") || "Song"}.json`);
}
