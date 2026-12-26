import {
  type PointerEvent as ReactPointerEvent,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { type Handle, Handles, nearest } from "./Handles";
import { type Param, beginEdit, edit, editOnce, endEdit, store } from "./connection";
import { bend } from "./curve";
import { clamp, follow } from "./drag";
import { type Head, useHeads } from "./heads";
import { title } from "./layout";
import { useSize } from "./size";

const PAD = 12;
/** The widest a timed stage can be, and the narrowest, so that handles never sit on each other. */
const WIDE = 110;
const NARROW = 16;
const SUSTAIN = 70;
/** A strip above the shape for the caption, so that the two never cross. */
const TOP = 14;
/** Voices that get a dot: the newest bright, the rest faint. */
const DOTS = 8;
/** In the order the synth numbers them. */
const STAGES = [
  ["delay", "Delay: waiting to start"],
  ["attack", "Attack: rising to full"],
  ["hold", "Hold: staying at full"],
  ["decay", "Decay: falling to sustain"],
  ["sustain", "Sustain: held while the key is down"],
  ["release", "Release: fading after key up"],
] as const;

/** An envelope drawn as its shape. Drag the dots for times and level, the small ones for curves. */
export function EnvEditor({ slot, params }: { slot: string; params: ReadonlyMap<string, Param> }) {
  const svg = useRef<SVGSVGElement>(null);
  const { width: W, height: H } = useSize(svg, 640, 180);
  const [held, setHeld] = useState<number | null>(null);
  const get = (name: string) => params.get(`${slot}.${name}`);
  const value = (name: string) => get(name)?.value ?? 0;
  const travel = (name: string) => {
    const p = get(name);
    return p ? Math.pow((p.value - p.min) / (p.max - p.min), p.skew) : 0;
  };
  const width = (name: string) => NARROW + travel(name) * (WIDE - NARROW);
  const sustain = value("sustain") / 100;
  const tall = H - 2 * PAD - TOP;
  const y = (level: number) => H - PAD - level * tall;

  const stages = ["delay", "attack", "hold", "decay", "release"].map(width);
  // Short envelopes are stretched, with room left to drag them longer.
  const fit = (0.85 * (W - 2 * PAD)) / (stages.reduce((a, b) => a + b, SUSTAIN) || 1);
  // Even the longest envelope fits, however narrow the screen.
  const longest = (W - 2 * PAD) / (5 * WIDE + SUSTAIN);
  const zoom = held ?? Math.max(longest, fit);
  const [wDelay = 0, wAttack = 0, wHold = 0, wDecay = 0, wRelease = 0] = stages.map((w) => w * zoom);
  const delay = PAD + wDelay;
  const attack = delay + wAttack;
  const hold = attack + wHold;
  const decay = hold + wDecay;
  const off = decay + SUSTAIN * zoom;
  const release = off + wRelease;

  // Envelope 1 is the volume. The others only run once something takes from them.
  const { routes } = useSyncExternalStore(store.subscribe, store.get);
  const used = slot === "env1" || routes.some((r) => r.src === slot || r.via === slot);
  const resting = used
    ? "Play a note to watch it move"
    : `Not in use: drag ${title(slot)} onto a knob`;

  // Where each stage of the shape starts and ends, across.
  const across = [
    [PAD, delay],
    [delay, attack],
    [attack, hold],
    [hold, decay],
    [decay, off],
    [off, release],
  ];
  const dots = useRef<(SVGCircleElement | null)[]>([]);
  const lit = useRef<SVGRectElement>(null);
  const caption = useRef<SVGTextElement>(null);
  const clip = useId();
  useHeads(slot, (heads: readonly Head[]) => {
    dots.current.forEach((circle, i) => {
      const head = heads[i];
      if (!circle) return;
      // One that has finished fades where it was.
      circle.classList.toggle("gone", !head);
      if (!head) return;
      const [x0 = PAD, x1 = PAD] = across[head.stage] ?? [];
      // Sustain has no length of its own, so the dot waits in the middle of it.
      const x = x0 + (x1 - x0) * (head.stage === 4 ? 0.5 : head.progress);
      circle.setAttribute("cx", String(x));
      circle.setAttribute("cy", String(y(head.level)));
      circle.classList.toggle("holding", head.stage === 4);
      if (i === 0) lit.current?.setAttribute("width", String(x));
    });
    const newest = heads[0];
    if (!newest) lit.current?.setAttribute("width", "0");
    const [name, says] = (newest && STAGES[newest.stage]) || [undefined, resting];
    if (caption.current) caption.current.textContent = says;
    // The knob for the stage in play lights up with it.
    const section = svg.current?.closest("section");
    if (name) section?.setAttribute("data-stage", name);
    else section?.removeAttribute("data-stage");
  });

  const stage = (x0: number, x1: number, a: number, b: number, curve: string) =>
    Array.from({ length: 24 }, (_, i) => {
      const t = (i + 1) / 24;
      return `L ${x0 + (x1 - x0) * t} ${y(a + (b - a) * bend(t, value(curve) / 100))}`;
    }).join(" ");
  const path = [
    `M ${PAD} ${y(0)} L ${delay} ${y(0)}`,
    stage(delay, attack, 0, 1, "attack_curve"),
    `L ${hold} ${y(1)}`,
    stage(hold, decay, 1, sustain, "decay_curve"),
    `L ${off} ${y(sustain)}`,
    stage(off, release, sustain, 0, "release_curve"),
  ].join(" ");

  /** A drag along moves the time; up and down, if the dot has one, the level. */
  const timed = (time: string, level?: string) => (e: ReactPointerEvent) => {
    const p = get(time);
    if (!p) return;
    const from = travel(time);
    const fromLevel = level ? value(level) : 0;
    const ids = [time, ...(level ? [level] : [])].map((n) => `${slot}.${n}`);
    ids.forEach(beginEdit);
    setHeld(zoom);
    follow(
      e,
      (dx, dy) => {
        const next = clamp(from + dx / zoom / (WIDE - NARROW));
        edit(`${slot}.${time}`, p.min + (p.max - p.min) * Math.pow(next, 1 / p.skew));
        if (level) {
          const moved = fromLevel - (dy / tall) * 100;
          edit(`${slot}.${level}`, clamp(moved, 0, 100));
        }
      },
      () => {
        ids.forEach(endEdit);
        setHeld(null);
      },
    );
  };
  const curved = (name: string, up: number) => (e: ReactPointerEvent) => {
    const id = `${slot}.${name}`;
    const from = value(name);
    beginEdit(id);
    follow(
      e,
      (_, dy) => edit(id, clamp(from - dy * up, -100, 100)),
      () => endEdit(id),
    );
  };

  const dot = (label: string, x: number, level: number, down: Handle["down"]): Handle => ({
    key: label,
    label,
    x,
    y: y(level),
    down,
  });
  const middle = (name: string, x: number, a: number, b: number, up: number): Handle => ({
    key: name,
    label: name.replace("_", " "),
    hint: "Drag up or down to bend. Double click for straight.",
    curve: true,
    x,
    y: y(a + (b - a) * bend(0.5, value(name) / 100)),
    down: curved(name, up),
    double: () => editOnce(`${slot}.${name}`, 0),
  });
  const handles = [
    middle("attack_curve", (delay + attack) / 2, 0, 1, -1),
    middle("decay_curve", (hold + decay) / 2, 1, sustain, 1),
    middle("release_curve", (off + release) / 2, sustain, 0, 1),
    dot("delay", delay, 0, timed("delay")),
    dot("attack", attack, 1, timed("attack")),
    dot("hold", hold, 1, timed("hold")),
    dot("decay and sustain", decay, sustain, timed("decay", "sustain")),
    dot("release", release, 0, timed("release")),
  ];

  return (
    <svg
      ref={svg}
      className="editor"
      aria-label={`shape of ${slot}`}
      onPointerDown={(e) => nearest(handles, e, e.pointerType === "touch")?.down(e)}
      onDoubleClick={(e) => nearest(handles, e)?.double?.()}
    >
      <clipPath id={clip}>
        <rect ref={lit} x={0} y={0} width={0} height={H} />
      </clipPath>
      <path className="under" d={`${path} Z`} />
      {/* The part the newest note has been through. */}
      <path className="under lit" d={`${path} Z`} clipPath={`url(#${clip})`} />
      <path className="shape" d={path} />
      <text ref={caption} className="caption" x={W - PAD} y={PAD + 2} />
      <Handles handles={handles} />
      {Array.from({ length: DOTS }, (_, i) => (
        <circle
          key={i}
          ref={(circle) => void (dots.current[i] = circle)}
          className={i ? "head other gone" : "head gone"}
          r={i ? 4 : 6}
        />
      ))}
    </svg>
  );
}
