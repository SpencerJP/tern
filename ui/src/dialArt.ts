// The body of a knob: a knurled metal puck seen from slightly above, a bar round it for the value,
// and a small screen showing what the knob does. Drawn about (0, 0) in an 80 unit box, leaving the
// outside for the modulation rings.

type Context = CanvasRenderingContext2D;

export type Look = {
  id: string;
  /** Travel from 0 to 1, and the value that is there. */
  travel: number;
  value: number;
  min: number;
  max: number;
  /** Where the bar fills from. */
  rest: number;
  /** A colour as #rrggbb. */
  accent: string;
  /** How far the knob is pressed, from 0 to 1. */
  grab: number;
  /** Seconds the face has been moving, and how far anything going round has gone. */
  clock: number;
  spin: number;
};

/** The canvas is this many units across, so that shadows and glows are not cut off. */
export const BOX = 112;

const TAU = Math.PI * 2;
const INK = "#ffffff";
const SOFT = "#ffffff30";

const clamp = (v: number, low = 0, high = 1) => Math.min(high, Math.max(low, v));
/** Travel to a canvas angle: 270 degrees from the bottom left round to the bottom right. */
const angle = (travel: number) => ((135 + travel * 270) * Math.PI) / 180;

function circle(c: Context, x: number, y: number, r: number, fill?: string | CanvasGradient) {
  c.beginPath();
  c.arc(x, y, Math.max(0, r), 0, TAU);
  if (fill) {
    c.fillStyle = fill;
    c.fill();
  }
}

function path(c: Context, points: [number, number][], colour: string, width = 2) {
  c.beginPath();
  points.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
  c.strokeStyle = colour;
  c.lineWidth = width;
  c.lineCap = "round";
  c.lineJoin = "round";
  c.stroke();
}

function spoke(c: Context, a: number, from: number, to: number, colour: string, width: number) {
  const [x, y] = [Math.cos(a), Math.sin(a)];
  path(c, [[x * from, y * from], [x * to, y * to]], colour, width);
}

function arc(c: Context, r: number, from: number, to: number, colour: string, width: number) {
  c.beginPath();
  c.arc(0, 0, r, angle(from), angle(Math.max(to, from + 0.001)));
  c.strokeStyle = colour;
  c.lineWidth = width;
  c.lineCap = "round";
  c.stroke();
}

function gradient(c: Context, y0: number, y1: number, stops: [number, string][]) {
  const g = c.createLinearGradient(0, y0, 0, y1);
  for (const [at, colour] of stops) g.addColorStop(at, colour);
  return g;
}

/** Canvas shadows ignore the transform, so they are scaled here. */
function shadow(c: Context, blur: number, y: number, colour = "#000b") {
  const scale = c.getTransform().a;
  c.shadowColor = colour;
  c.shadowBlur = blur * scale;
  c.shadowOffsetY = y * scale;
}

/* ---- The faces, each drawn in a box from -17 to 17. */

type Face = Look & { c: Context };
type Draw = (f: Face) => void;

const rect = (c: Context, x: number, y: number, w: number, h: number, fill: string) => {
  c.fillStyle = fill;
  c.fillRect(x, y, w, h);
};

function faded(c: Context, alpha: number, draw: () => void) {
  c.save();
  c.globalAlpha = alpha;
  draw();
  c.restore();
}

function points(y: (x: number) => number, from = -17, to = 17) {
  const list: [number, number][] = [];
  for (let x = from; x <= to; x += 1) list.push([x, y(x)]);
  return list;
}

/** A curve with the area under it tinted. */
function curve({ c, accent }: Face, y: (x: number) => number) {
  const line = points(y);
  faded(c, 0.28, () => {
    c.beginPath();
    c.moveTo(-17, 14);
    for (const [x, v] of line) c.lineTo(x, v);
    c.lineTo(17, 14);
    c.fillStyle = accent;
    c.fill();
  });
  path(c, line, accent);
}

function text(c: Context, words: string, y: number, size: number) {
  c.fillStyle = INK;
  c.font = `700 ${size}px "IBM Plex Sans", system-ui`;
  c.textAlign = "center";
  c.fillText(words, 0, y);
}

const signed = (v: number) => `${v > 0 ? "+" : ""}${Math.round(v)}`;

const level: Draw = ({ c, travel, clock, accent }) => {
  for (let i = 0; i < 7; i++) {
    const h = (3 + 26 * travel) * (0.4 + 0.6 * Math.abs(Math.sin(i * 1.7 + clock * 7)));
    rect(c, -16 + i * 4.8, 13 - h, 3, h, accent);
  }
};

const macro: Draw = ({ c, travel, clock, accent }) => {
  const r = 4 + travel * 13;
  c.beginPath();
  for (let i = 0; i <= 16; i++) {
    const a = (i / 16) * TAU + clock;
    const q = i % 2 ? r * 0.5 : r;
    c.lineTo(Math.cos(a) * q, Math.sin(a) * q);
  }
  c.fillStyle = accent;
  c.fill();
  circle(c, 0, 0, 2.5, INK);
};

const pan: Draw = ({ c, travel, accent }) => {
  const x = (travel - 0.5) * 26;
  for (const side of [-1, 1]) {
    const near = 1 - Math.abs(side * 13 - x) / 26;
    for (let i = 1; i <= 3; i++) {
      c.beginPath();
      const middle = side < 0 ? 0 : Math.PI;
      c.arc(side * 16, 0, i * 3.4, middle - 0.8, middle + 0.8);
      c.strokeStyle = near > i / 4 ? accent : SOFT;
      c.lineWidth = 1.4;
      c.stroke();
    }
  }
  circle(c, x, 0, 4.5, accent);
};

const phase: Draw = ({ c, travel, clock, accent }) => {
  const wave = (x: number) => Math.sin((x / 34) * TAU + travel * TAU + clock * 3) * 9;
  path(c, points(wave), accent);
  path(c, [[-12, -14], [-12, 14]], SOFT, 1);
  circle(c, -12, wave(-12), 3, INK);
};

const random: Draw = ({ c, travel, clock, accent }) => {
  for (let i = 0; i < 15; i++) {
    const y = Math.sin(i * 91.7) * travel * 14 + Math.sin(clock * 9 + i * 2) * travel * 3;
    circle(c, -16 + i * 2.3, y, 1.7, i % 3 ? accent : INK);
  }
};

const octave: Draw = ({ c, value, min, max, accent }) => {
  const count = Math.round(max - min) + 1;
  const at = Math.round(value - min);
  const h = 30 / count;
  for (let i = 0; i < count; i++) {
    const w = i === at ? 28 : min + i === 0 ? 20 : 14;
    rect(c, -w / 2, 15 - (i + 1) * h + 0.6, w, h - 1.2, i === at ? accent : SOFT);
  }
};

const semi: Draw = ({ c, value, accent }) => {
  const note = ((Math.round(value) % 12) + 12) % 12;
  [0, 2, 4, 5, 7, 9, 11].forEach((n, i) => {
    rect(c, -17 + i * 4.9, -10, 4.2, 22, n === note ? accent : SOFT);
  });
  for (const [n, i] of [[1, 0], [3, 1], [6, 3], [8, 4], [10, 5]] as const) {
    rect(c, -13.9 + i * 4.9, -10, 3.2, 13, n === note ? accent : INK);
  }
  text(c, signed(value), -12, 7);
};

const fine: Draw = ({ c, value, max, clock, accent }) => {
  for (let i = -4; i <= 4; i++) {
    spoke(c, -Math.PI / 2 + i * 0.24, i ? 14 : 12, 17, i ? SOFT : INK, i ? 1 : 2);
  }
  const a = -Math.PI / 2 + (value / max) * 0.96 + Math.sin(clock * 14) * 0.02;
  path(c, [[0, 6], [Math.cos(a) * 19, 6 + Math.sin(a) * 19]], accent, 2.2);
  circle(c, 0, 6, 2.5, INK);
};

const pitch: Draw = ({ c, travel, clock, accent }) => {
  for (let i = -2; i <= 2; i++) path(c, [[-17, i * 6], [17, i * 6]], SOFT, 0.8);
  const y = -(travel - 0.5) * 28 + Math.sin(clock * 5) * 0.8;
  c.beginPath();
  c.ellipse(-2, y, 5, 3.6, -0.4, 0, TAU);
  c.fillStyle = accent;
  c.fill();
  path(c, [[2.6, y - 1], [2.6, y - 13]], accent, 1.6);
};

const position: Draw = ({ c, travel, accent }) => {
  const at = travel * 4;
  for (let i = 4; i >= 0; i--) {
    const near = clamp(1 - Math.abs(i - at));
    const [ox, oy, blend] = [-5 + i * 2.4, 8 - i * 4.6, i / 4];
    const wave = (x: number) => {
      const s = Math.sin(((x - ox + 12) / 24) * TAU);
      return oy - (s * (1 - blend) + (s > 0 ? 1 : -1) * blend) * 5;
    };
    faded(c, 0.35 + near * 0.65, () =>
      path(c, points(wave, ox - 12, ox + 12), near > 0.4 ? accent : SOFT, 1 + near * 1.4),
    );
  }
};

const voices: Draw = ({ c, value, clock, accent }) => {
  const count = Math.round(value);
  for (let i = 0; i < count; i++) {
    const r = count > 1 ? Math.sqrt((i + 0.3) / count) * 15 : 0;
    const a = i * 2.4 + clock * 1.5;
    circle(c, Math.cos(a) * r, Math.sin(a) * r, count > 8 ? 2 : 3.2, i ? accent : INK);
  }
};

const detune: Draw = ({ c, travel, clock, accent }) => {
  for (const s of [-1, 1, 0]) {
    const wave = (x: number) => Math.sin(x * 0.28 + clock * 4 + s * travel * 2.2) * 8 + s * travel * 7;
    path(c, points(wave), s ? accent : INK, s ? 1.6 : 1.8);
  }
};

const width: Draw = ({ c, travel, accent }) => {
  const w = 3 + travel * 14;
  for (const s of [-1, 1]) {
    path(c, [[0, 0], [s * w, 0]], accent, 2.4);
    path(c, [[s * (w - 4), -4.5], [s * w, 0], [s * (w - 4), 4.5]], accent, 2.4);
  }
  path(c, [[0, -9], [0, 9]], SOFT, 1.2);
};

const blend: Draw = ({ c, travel, clock, accent }) => {
  for (let i = -3; i <= 3; i++) {
    const h = i ? 3 + travel * 20 * (1 - (Math.abs(i) - 1) * 0.16) : 22 - travel * 9;
    rect(c, i * 4.8 - 1.6, -h / 2, 3.2, h * (0.9 + 0.1 * Math.sin(clock * 6 + i)), i ? accent : INK);
  }
};

const warp: Draw = ({ c, travel, clock, accent }) => {
  const wave = (x: number) =>
    Math.sin(x * 0.3 + clock * 5) * (1 - travel + travel * Math.sin(x * 1.4)) * 11;
  path(c, points(wave), accent, 1.8);
};

const drive: Draw = (f) => {
  path(f.c, [[-17, 0], [17, 0]], SOFT, 0.8);
  curve(f, (x) => -clamp(Math.sin(x * 0.3 + f.clock * 4) * (1 + f.travel * 5), -1, 1) * 11);
};

const cutoff: Draw = (f) => {
  const at = -14 + f.travel * 28;
  curve(f, (x) =>
    x < at ? -4 - Math.exp(-((x - at + 3) ** 2) / 10) * 4 : Math.min(14, -4 + (x - at) * 1.7),
  );
  path(f.c, [[at, -13], [at, 14]], SOFT, 1);
};

const resonance: Draw = (f) => {
  const peak = f.travel * 15 * (1 + Math.sin(f.clock * 12) * 0.06);
  curve(f, (x) => (x < 3 ? 2 : 2 + (x - 3) * 1.1) - peak * Math.exp(-((x - 3) ** 2) / (14 - f.travel * 9)));
};

const character: Draw = ({ c, travel, clock, accent }) => {
  const wave = (x: number) => {
    const sine = Math.sin(x * 0.37 + clock * 3);
    const triangle = Math.asin(sine) * 0.64;
    const square = sine > 0 ? 1 : -1;
    const v =
      travel < 0.5
        ? triangle + (sine - triangle) * travel * 2
        : sine + (square - sine) * (travel - 0.5) * 1.6;
    return -v * 11;
  };
  path(c, points(wave), accent);
};

const morph: Draw = (f) => {
  curve(f, (x) => {
    const low = x < 0 ? -6 : -6 + x * 1.3;
    const band = -9 + Math.abs(x) * 1.3;
    const high = x > 0 ? -6 : -6 - x * 1.3;
    const u = f.travel * 2;
    return Math.min(14, u < 1 ? low + (band - low) * u : band + (high - band) * (u - 1));
  });
};

const tone: Draw = ({ c, travel, accent }) => {
  for (let i = 0; i < 9; i++) {
    const x = i / 8;
    const keep = clamp((travel + 0.12 - x) * 6);
    const h = 4 + 20 * (1 - x * 0.6) * (0.15 + 0.85 * keep);
    rect(c, -16 + i * 3.8, 13 - h, 2.6, h, keep > 0.5 ? accent : SOFT);
  }
};

const damping: Draw = ({ c, travel, accent }) => {
  for (let row = 0; row < 4; row++) {
    for (let i = 0; i < 8; i++) {
      const keep = clamp(1 - (i / 7 - travel) * row * 1.4);
      faded(c, (1 - row * 0.2) * (0.15 + 0.85 * keep), () =>
        circle(c, -14 + i * 4, -11 + row * 7.4, 1.9, accent),
      );
    }
  }
};

const mix: Draw = ({ c, travel, accent }) => {
  circle(c, -6, 0, 10);
  c.strokeStyle = INK;
  c.lineWidth = 1.4;
  c.stroke();
  faded(c, 0.25 + travel * 0.75, () => circle(c, 6, 0, 10, accent));
  path(c, [[-14, 14], [14, 14]], SOFT, 2);
  path(c, [[-14, 14], [-14 + 28 * travel, 14.01]], accent, 2);
};

const rate: Draw = ({ c, travel, spin, accent }) => {
  circle(c, 0, 0, 13);
  c.strokeStyle = SOFT;
  c.lineWidth = 1.5;
  c.stroke();
  for (let i = 8; i >= 0; i--) {
    const a = spin - i * (0.08 + travel * 0.22);
    faded(c, 1 - i / 9, () =>
      circle(c, Math.cos(a) * 13, Math.sin(a) * 13, 3.4 - i * 0.25, accent),
    );
  }
  circle(c, 0, 0, 2 + travel * 3 * Math.abs(Math.sin(spin)), INK);
};

const smooth: Draw = ({ c, travel, clock, accent }) => {
  const wave = (x: number) => {
    const u = x * 0.22 + clock * 2;
    const stepped = Math.round(Math.sin(Math.floor(u / 0.9) * 0.9) * 2) / 2;
    return -(stepped * (1 - travel) + Math.sin(u - 0.45) * travel) * 11;
  };
  path(c, points(wave), accent);
};

const depth: Draw = ({ c, travel, clock, accent }) => {
  const h = 2 + travel * 12;
  path(c, [[-17, -h], [17, -h]], SOFT, 0.8);
  path(c, [[-17, h], [17, h]], SOFT, 0.8);
  path(c, points((x) => Math.sin(x * 0.3 + clock * 4) * h), accent);
};

const feedback: Draw = ({ c, value, clock, accent }) => {
  const amount = Math.abs(value) / 100;
  const way = value < 0 ? -1 : 1;
  const coil = Array.from({ length: 91 }, (_, i): [number, number] => {
    const u = i / 90;
    const a = u * TAU * (0.5 + amount * 3) * way - Math.PI / 2 + clock * 2 * way;
    const r = 15 * (1 - u * (0.15 + amount * 0.75));
    return [Math.cos(a) * r, Math.sin(a) * r];
  });
  path(c, coil, accent, 1.8);
  circle(c, ...coil[0]!, 3, INK);
};

const time: Draw = ({ c, travel, clock, accent }) => {
  const gap = 4 + travel * 13;
  path(c, [[-17, 11], [17, 11]], SOFT, 1);
  for (let i = 0; i < 6 && -14 + i * gap <= 16; i++) {
    const x = -14 + i * gap;
    const lit = clock > 0 && Math.floor((clock * 3) / (0.3 + travel)) % 6 === i;
    path(c, [[x, 11], [x, 11 - 22 * (1 - i * 0.14)]], lit ? INK : accent, 3);
  }
};

type Stage = "delay" | "attack" | "hold" | "decay" | "sustain" | "release";

/** The envelope, with the part this knob sets lit. */
const stage =
  (part: Stage): Draw =>
  ({ c, travel, accent }) => {
    const length = (of: Stage) => (part === of ? 2 + travel * 13 : 5);
    const held = part === "sustain" ? 11 - travel * 22 : -1;
    const shape: [number, number][] = [[-17, 12]];
    let lit: [number, number][] = [];
    const go = (of: Stage, x: number, y: number) => {
      if (of === part) lit = [shape[shape.length - 1]!, [x, y]];
      shape.push([x, y]);
    };
    const x = () => shape[shape.length - 1]![0];
    if (part === "delay") go("delay", x() + length("delay"), 12);
    go("attack", x() + length("attack"), -12);
    if (part === "hold") go("hold", x() + length("hold"), -12);
    go("decay", x() + length("decay"), held);
    go("sustain", x() + 7, held);
    go("release", Math.min(17, x() + length("release")), 12);
    path(c, shape, SOFT, 1.6);
    path(c, lit, accent, 3);
    circle(c, ...lit[1]!, 2.6, INK);
  };

const bend =
  (rising: boolean): Draw =>
  ({ c, value, clock, accent }) => {
    const power = Math.pow(4, -value / 100);
    const line = Array.from({ length: 31 }, (_, i): [number, number] => {
      const q = Math.pow(i / 30, power);
      return [-15 + i, rising ? 12 - q * 24 : -12 + q * 24];
    });
    path(c, [line[0]!, line[30]!], SOFT, 1);
    path(c, line, accent, 2.8);
    circle(c, ...line[Math.round(((clock * 0.6) % 1) * 30)]!, 2.8, INK);
  };

const glide: Draw = ({ c, travel, clock, accent }) => {
  const w = travel * 13;
  const line: [number, number][] = [[-17, 8]];
  for (let i = 0; i <= 16; i++) {
    const u = i / 16;
    line.push([-4 - w + u * (8 + 2 * w), 8 - 16 * u * u * (3 - 2 * u)]);
  }
  line.push([17, -8]);
  path(c, line, accent, 2.4);
  const u = (clock * 0.7) % 1;
  circle(c, ...line[Math.floor(u * line.length)]!, 3, INK);
};

const wheel: Draw = ({ c, value, accent }) => {
  const rise = -clamp(value / 48, -1, 1) * 13;
  path(c, [[-15, 0], [15, 0]], SOFT, 1);
  const line = Array.from({ length: 21 }, (_, i): [number, number] => {
    const u = i / 20;
    return [-15 + u * 26, rise * u * u];
  });
  path(c, line, accent, 2.6);
  circle(c, 11, rise, 3.5, INK);
  text(c, signed(value), rise > 0 ? -9 : 14, 8);
};

const velocity: Draw = ({ c, travel, clock, accent }) => {
  const hit = clock ? Math.abs(Math.sin(clock * 5)) : 0;
  const h = 4 + travel * 13;
  rect(c, -9, 6 + hit * travel * 3, 18, 9, INK);
  path(c, [[0, 2 - h + hit * h], [0, 4 - h * 0.3 + hit * h * 0.3]], accent, 5);
  for (const s of [-1, 1]) path(c, [[s * 11, 5], [s * (11 + travel * 6), 5 - travel * 7]], accent, 1.8);
};

const bits: Draw = ({ c, value, clock, accent }) => {
  const levels = Math.max(1, Math.pow(2, Math.min(value, 6)) - 1);
  const wave = (x: number) => {
    const v = Math.sin(x * 0.19 + clock * 3) * 0.5 + 0.5;
    return -((Math.round(v * levels) / levels) * 2 - 1) * 12;
  };
  path(c, points(wave), accent);
};

const samples: Draw = ({ c, travel, clock, accent }) => {
  const count = Math.round(4 + travel * 18);
  path(c, [[-17, 0], [17, 0]], SOFT, 0.8);
  for (let i = 0; i < count; i++) {
    const x = -16 + (i * 32) / (count - 1);
    const y = -Math.sin(x * 0.19 + clock * 3) * 12;
    path(c, [[x, 0], [x, y]], accent, 1.2);
    circle(c, x, y, count > 14 ? 1.4 : 2.2, accent);
  }
};

const threshold: Draw = ({ c, travel, clock, accent }) => {
  const at = 13 - travel * 26;
  for (let i = 0; i < 7; i++) {
    const top = 13 - (6 + 20 * Math.abs(Math.sin(i * 2.3 + clock * 5)));
    rect(c, -16 + i * 4.8, Math.max(top, at), 3, 13 - Math.max(top, at), SOFT);
    if (top < at) rect(c, -16 + i * 4.8, top, 3, at - top, accent);
  }
  path(c, [[-18, at], [18, at]], INK, 1.6);
};

const ratio: Draw = ({ c, value, accent }) => {
  path(c, [[-15, 14], [15, -16]], SOFT, 0.8);
  path(c, [[-15, 14], [-2, 1], [15, 1 - 17 / value]], accent, 2.8);
  circle(c, -2, 1, 2.8, INK);
};

const shelf =
  (kind: "low" | "mid" | "high"): Draw =>
  (f) => {
    const lift = (f.value / f.max) * 11;
    path(f.c, [[-17, 0], [17, 0]], SOFT, 0.8);
    curve(f, (x) => {
      const share =
        kind === "low"
          ? 1 / (1 + Math.exp((x + 3) / 2.5))
          : kind === "high"
            ? 1 / (1 + Math.exp(-(x - 3) / 2.5))
            : Math.exp((-x * x) / 45);
      return -lift * share;
    });
  };

const frequency: Draw = (f) => {
  for (let i = 0; i <= 10; i++) {
    path(f.c, [[-16 + i * 3.2, 13], [-16 + i * 3.2, i % 5 ? 10 : 7]], SOFT, 1);
  }
  const at = -16 + f.travel * 32;
  curve(f, (x) => 10 - 18 * Math.exp(-((x - at) ** 2) / 14));
  circle(f.c, at, -9, 2.6, INK);
};

const q: Draw = (f) => {
  const spread = 190 * Math.pow(1 - f.travel, 2.2) + 4;
  curve(f, (x) => 10 - 21 * Math.exp((-x * x) / spread));
};

const size: Draw = ({ c, travel, clock, accent }) => {
  const s = 4 + travel * 11;
  const d = s * 0.45;
  c.strokeStyle = SOFT;
  c.lineWidth = 1.3;
  c.strokeRect(-s + d, -s - d + 2, s * 1.6, s * 1.6);
  for (const [x, y] of [[-s, -s], [s * 0.6, -s], [-s, s * 0.6], [s * 0.6, s * 0.6]] as const) {
    path(c, [[x, y + 2], [x + d, y - d + 2]], SOFT, 1.3);
  }
  c.strokeStyle = accent;
  c.lineWidth = 2;
  c.strokeRect(-s, -s + 2, s * 1.6, s * 1.6);
  if (!clock) return;
  const r = (clock * 14) % (s * 1.4);
  faded(c, 1 - r / (s * 1.4), () => {
    circle(c, -s * 0.2, 2 - s * 0.2, r * 0.6);
    c.strokeStyle = INK;
    c.stroke();
  });
};

const tail: Draw = ({ c, travel, clock, accent }) => {
  const fall = 3 + travel * 26;
  for (let i = 0; i < 16; i++) {
    const x = -16 + i * 2.2;
    const flicker = 0.55 + 0.45 * Math.abs(Math.sin(i * 5.3 + clock * 8));
    path(c, [[x, 12], [x, 12 - 26 * Math.exp(-(i * 2.2) / fall) * flicker]], accent, 1.4);
  }
};

const predelay: Draw = ({ c, travel, accent }) => {
  const at = -10 + travel * 20;
  path(c, [[-15, 12], [-15, -13]], INK, 3);
  path(c, [[-12, 0], [at - 2, 0]], SOFT, 1);
  for (let i = 0; i < 8 && at + i * 2.6 <= 17; i++) {
    const x = at + i * 2.6;
    path(c, [[x, 12], [x, 12 - 20 * Math.exp(-i / 4)]], accent, 1.6);
  }
};

/** Faces by the end of a parameter's ID, the longest ending that matches first. */
const FACES: [string, Draw][] = [
  ["env.delay", stage("delay")],
  ["env.attack", stage("attack")],
  ["env.hold", stage("hold")],
  ["env.decay", stage("decay")],
  ["env.sustain", stage("sustain")],
  ["env.release", stage("release")],
  ["compressor.attack", stage("attack")],
  ["compressor.release", stage("release")],
  ["bitcrush.rate", samples],
  ["reverb.decay", tail],
  ["warp.amount", warp],
  ["low.gain", shelf("low")],
  ["mid.gain", shelf("mid")],
  ["high.gain", shelf("high")],
  [".low", shelf("low")],
  [".mid", shelf("mid")],
  [".high", shelf("high")],
  [".level", level],
  [".gain", level],
  [".makeup", level],
  [".output", level],
  [".value", macro],
  [".pan", pan],
  [".phase", phase],
  [".random", random],
  [".octave", octave],
  [".semi", semi],
  [".fine", fine],
  [".pitch", pitch],
  [".tune", pitch],
  [".position", position],
  [".unison", voices],
  [".detune", detune],
  [".width", width],
  [".blend", blend],
  [".drive", drive],
  [".cutoff", cutoff],
  [".resonance", resonance],
  [".character", character],
  [".morph", morph],
  [".tone", tone],
  [".damping", damping],
  [".mix", mix],
  [".rate", rate],
  [".smooth", smooth],
  [".depth", depth],
  [".feedback", feedback],
  [".delay", time],
  [".time", time],
  [".time_r", time],
  [".attack_curve", bend(true)],
  [".decay_curve", bend(false)],
  [".release_curve", bend(false)],
  [".glide", glide],
  [".bend_up", wheel],
  [".bend_down", wheel],
  [".velocity", velocity],
  [".bits", bits],
  [".threshold", threshold],
  [".ratio", ratio],
  [".frequency", frequency],
  [".q", q],
  [".size", size],
  [".predelay", predelay],
];

/** A knob nobody has drawn a face for has a plain screen. */
function faceOf(id: string) {
  // So that "env3.attack" reads as "env.attack".
  const plain = id.replace(/^env\d+/, "env");
  return FACES.find(([end]) => plain.endsWith(end))?.[1];
}

/* ---- The puck. */

/** How far the top is squashed by being seen from above. */
const TILT = 0.91;
const RIDGES = 44;

/** Draws onto a context whose origin is the middle of the dial, in dial units. */
export function drawDial(c: Context, look: Look) {
  const { travel, rest, accent, grab } = look;
  const turn = angle(travel);
  const side = 4.5 - grab * 2;
  const top = -side / 2 - 0.5;

  c.save();
  c.translate(0, -0.5);
  c.scale(1, TILT);
  arc(c, 28, 0, 1, "#07080b", 5.5);
  arc(c, 28, 0, 1, "#343947", 3.5);
  shadow(c, 7, 0, accent);
  arc(c, 28, Math.min(rest, travel), Math.max(rest, travel), accent, 3.5);
  c.restore();

  const disc = (y: number, r: number, fill: string) => {
    c.beginPath();
    c.ellipse(0, y, r, r * TILT, 0, 0, TAU);
    c.fillStyle = fill;
    c.fill();
  };
  c.save();
  shadow(c, 9, 6);
  disc(top + side, 23, "#1c1e24");
  c.restore();
  for (let y = side; y > 0; y -= 0.6) disc(top + y, 23, "#4b4f59");
  // The ridges down the side, which only show on the near half.
  for (let n = 0; n < RIDGES; n++) {
    const a = turn + (n / RIDGES) * TAU;
    if (Math.sin(a) < 0) continue;
    const [x, y] = [Math.cos(a) * 23, top + Math.sin(a) * 23 * TILT];
    path(c, [[x, y + 0.5], [x, y + side]], Math.cos(a) < 0 ? "#aab0bc" : "#24262d", 1.1);
  }

  c.save();
  c.translate(0, top);
  c.scale(1, TILT);
  circle(c, 0, 0, 23, gradient(c, -23, 23, [[0, "#b9bec9"], [1, "#3a3e47"]]));
  for (let n = 0; n < RIDGES; n++) {
    const a = turn + (n / RIDGES) * TAU;
    spoke(c, a, 21, 22.6, Math.sin(a) < 0 ? "#eef0f5aa" : "#00000077", 1.2);
  }
  circle(c, 0, 0, 21, "#7d838f");
  circle(c, 0, 0, 20.2, gradient(c, -20, 20, [[0, "#07080b"], [1, "#181b23"]]));

  c.save();
  circle(c, 0, 0, 19.7);
  c.clip();
  c.scale(0.96, 0.96);
  faceOf(look.id)?.({ ...look, c });
  c.restore();

  c.beginPath();
  c.ellipse(-4, -10, 11, 6, -0.35, 0, TAU);
  c.fillStyle = gradient(c, -17, -4, [[0, "#ffffff22"], [1, "#ffffff00"]]);
  c.fill();

  // Where it points, lit on the rim.
  spoke(c, turn, 20, 23, "#14151a", 4.6);
  spoke(c, turn, 20.4, 22.8, accent, 2.8);
  const [x, y] = [Math.cos(turn) * 22, Math.sin(turn) * 22];
  const light = c.createRadialGradient(x, y, 0, x, y, 8);
  light.addColorStop(0, accent);
  light.addColorStop(1, `${accent}00`);
  c.globalAlpha = 0.3 + grab * 0.5;
  c.globalCompositeOperation = "lighter";
  circle(c, x, y, 8, light);
  c.restore();
}
