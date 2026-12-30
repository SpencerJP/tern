/** Small line icons, drawn on a 24 by 24 grid. One meaning has one icon, wherever it appears. */
const PATHS = {
  tern: "M2 7c5-1 8 1 10 5 2-4 5-6 10-5-4 1-6 4-7 8l-3 4-3-4C8 11 6 8 2 7Z",
  wave: "M3 12v6L12 6v12l9-12v6",
  filter: "M3 8h8c4 0 4-3 5-3s2 14 5 14",
  env: "M3 19 8 5l4 6h5l4 8",
  lfo: "M2 12c2.5-9 7.5-9 10 0s7.5 9 10 0",
  matrix: "M5 5h.01M12 5h.01M19 5h.01M5 12h.01M12 12h.01M19 12h.01M5 19h.01M12 19h.01M19 19h.01M5 5l14 14",
  fx: "M12 3v5M12 16v5M3 12h5M16 12h5M6 6l2.5 2.5M15.5 15.5 18 18M6 18l2.5-2.5M15.5 8.5 18 6",
  macro: "M12 21a9 9 0 1 1 0-18 9 9 0 0 1 0 18ZM12 12l4-5",
  played: "M4 5h16v14H4zM9.3 5v8M14.6 5v8M9.3 13v6M14.6 13v6",
  tuning: "M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  unison: "M3 8c3-5 6-5 9 0s6 5 9 0M3 13c3-5 6-5 9 0s6 5 9 0M3 18c3-5 6-5 9 0s6 5 9 0",
  phase: "M12 21a9 9 0 1 1 0-18 9 9 0 0 1 0 18ZM12 3v18",
  warp: "M3 18c10 0 8-12 18-12M3 12h4M17 12h4",
  output: "M4 9v6h4l5 4V5L8 9ZM17 9c1.5 2 1.5 4 0 6M20 6c3 4 3 8 0 12",
  low: "M3 8h5c4 0 4 8 8 8h5",
  mid: "M3 17c6 0 5-11 9-11s3 11 9 11",
  high: "M3 16h5c4 0 4-8 8-8h5",
  time: "M12 21a9 9 0 1 1 0-18 9 9 0 0 1 0 18ZM12 7v5l3 2",
  save: "M5 4h11l4 4v12H4V4ZM8 4v5h7V4M8 20v-6h8v6",
  undo: "M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3",
  redo: "m15 14 5-5-5-5M20 9H10a6 6 0 0 0 0 12h3",
  back: "m15 5-7 7 7 7",
  next: "m9 5 7 7-7 7",
  up: "m5 15 7-7 7 7",
  down: "m5 9 7 7 7-7",
  to: "M4 12h16M14 6l6 6-6 6",
  close: "M6 6l12 12M18 6 6 18",
  remove: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  add: "M12 5v14M5 12h14",
  freeze: "M12 3v18M4.2 7.5l15.6 9M19.8 7.5l-15.6 9M9.5 4.5 12 7l2.5-2.5M9.5 19.5 12 17l2.5 2.5",
  grip: "M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01",
};

export type IconName = keyof typeof PATHS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden>
      <path d={PATHS[name]} />
    </svg>
  );
}

/** What a named choice looks like, on a 20 by 12 grid: wave shapes and filter responses. */
const GLYPHS: Record<string, string> = {
  Sine: "M1 6c3-7 6-7 9 0s6 7 9 0",
  Triangle: "M1 11 10 1l9 10",
  Saw: "M1 11 18 1v10",
  "Saw Up": "M1 11 18 1v10",
  "Saw Down": "M2 11V1l17 10",
  Square: "M1 11V1h9v10h9V1",
  Custom: "M1 9l5-6 4 5 4-7 5 8",
  Low: "M1 4h9c3 0 4 3 6 7",
  Band: "M1 11C6 11 7 2 10 2s4 9 9 9",
  High: "M19 4h-9C7 4 6 7 4 11",
  Notch: "M1 3h5c3 0 3 8 4 8s1-8 4-8h5",
  Ladder: "M1 6h7c2 0 2-5 4-5s2 7 4 10",
  Comb: "M1 11 3 2l3 9 2-9 3 9 2-9 3 9 2-9",
  Formant: "M1 11c3 0 3-9 5-9s2 7 4 7 2-6 4-6 2 8 5 8",
  Phaser: "M1 2h2c2 0 2 9 3 9s1-9 4-9 3 9 4 9 1-9 3-9h2",
};

export function Glyph({ choice }: { choice: string }) {
  const path = GLYPHS[choice] ?? GLYPHS[choice.replace(/ \d+$/, "")];
  return path ? (
    <svg className="glyph" viewBox="0 0 20 12" aria-hidden>
      <path d={path} />
    </svg>
  ) : null;
}
