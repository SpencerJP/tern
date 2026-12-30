import assert from "node:assert/strict";
import { test } from "node:test";
import { parseNotes, pitch } from "./notation.ts";

test("notes have the names the piano roll gives them", () => {
  const names = ["C4", "c4", "A0", "F#3", "Bb2", "b4", "bb4", "C-1", "G9", "60", 61];
  assert.deepEqual(names.map(pitch), [60, 60, 21, 54, 46, 71, 70, 0, 127, 60, 61]);
  for (const bad of ["H2", "C", "G#9", "Cb-1", "128", "-1", "", "C4.5", 60.5]) {
    assert.throws(() => pitch(bad), /is not a note/, String(bad));
  }
});

test("notes, chords, fractions and velocities are read", () => {
  assert.deepEqual(parseNotes("C2:0:1, C4+E4:1/2:.5:1\n G2:4/3:2/3"), [
    { note: 36, at: 0, length: 1, velocity: 0.8 },
    { note: 60, at: 0.5, length: 0.5, velocity: 1 },
    { note: 64, at: 0.5, length: 0.5, velocity: 1 },
    { note: 43, at: 4 / 3, length: 2 / 3, velocity: 0.8 },
  ]);
  assert.equal(parseNotes("C4:3+1/3:1/3")[0]!.at, 3 + 1 / 3);
  assert.deepEqual(parseNotes("  "), []);
});

test("what is wrong is quoted", () => {
  for (const bad of ["C4", "C4:0", "C4:0:1:1:1", "C4:x:1", "C4:0:", "C4:-1:1", "C4:1/0:1", "C4+:0:1", "C4:1+:1"]) {
    assert.throws(() => parseNotes(`D4:0:1 ${bad}`), /is not a note/, bad);
  }
});
