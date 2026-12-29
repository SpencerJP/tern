// Notes as people type them, such as "C4:0:1 C4+E4+G4:2:1/2:0.9". Part of the page's own language
// (tern.ts), and knows nothing of the page.

/** Times in beats, which are quarter notes, from the start of the clip. */
export type TypedNote = { note: number | string; at: number; length: number; velocity?: number };

/** How hard a note is hit unless it says. */
export const VELOCITY = 0.8;

const STEPS: Record<string, number> = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 };

/** The MIDI number of a note given as that or as a name. C4 is 60, as in the piano roll. */
export function pitch(name: string | number): number {
  const text = String(name).trim();
  const [, letter, bend, octave] = /^([a-g])([#b]?)(-?\d+)$/i.exec(text) ?? [];
  let number = /^\d+$/.test(text) ? Number(text) : NaN;
  if (letter) {
    const by = bend === "#" ? 1 : bend ? -1 : 0;
    number = STEPS[letter.toLowerCase()]! + by + (Number(octave) + 1) * 12;
  }
  if (number >= 0 && number <= 127) return number;
  throw new Error(
    `"${text}" is not a note: use C-1 to G9, such as F#3 or Bb2 (C4 is middle C), or 0 to 127`,
  );
}

/** A number, a fraction such as 1/3, or a sum of those such as 3+1/3. */
function beats(text: string): number {
  let sum = 0;
  for (const part of text.split("+")) {
    const [, over, under = 1] = /^(\d*\.?\d+)(?:\/(\d*\.?\d+))?$/.exec(part) ?? [];
    sum += over ? Number(over) / Number(under) : NaN;
  }
  return sum;
}

/** Reads notes written as `NOTE:START:LENGTH[:VELOCITY]`, with spaces or commas between them. Notes
 * joined by + are a chord. */
export function parseNotes(text: string): TypedNote[] {
  const items = text.split(/[\s,]+/).filter(Boolean);
  return items.flatMap((item) => {
    const [names = "", at = "", length = "", hard, ...more] = item.split(":");
    const velocity = hard === undefined ? VELOCITY : beats(hard);
    const [start, long] = [beats(at), beats(length)];
    if (more.length || ![start, long, velocity].every(Number.isFinite)) {
      throw new Error(
        `"${item}" is not a note: write NOTE:START:LENGTH or NOTE:START:LENGTH:VELOCITY, with times in beats, such as C4:0:1`,
      );
    }
    return names
      .split("+")
      .map((name) => ({ note: pitch(name), at: start, length: long, velocity }));
  });
}
