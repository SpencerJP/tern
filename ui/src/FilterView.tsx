import { useEffect, useRef, useSyncExternalStore } from "react";
import { live, responses, store, viewFilter } from "./connection";
import { useSize } from "./size";

/** The top and bottom of the picture, in dB. */
const TOP = 24;
const BOTTOM = -48;
/** At most one request this often, in ms: in the browser the synth works it out between blocks of
 * sound. */
const EVERY = 33;

/** How far across the picture a frequency is, 0 to 1. It runs from 20 Hz to 20 kHz by ear. */
const across = (hz: number) => Math.log(hz / 20) / Math.log(1000);
const hertz = (hz: number) => (hz >= 1000 ? `${(hz / 1000).toFixed(1)} kHz` : `${Math.round(hz)} Hz`);

/** What a filter lets through: low frequencies on the left, loud at the top. */
export function FilterView({ slot }: { slot: string }) {
  const { params, connected } = useSyncExternalStore(store.subscribe, store.get);
  const value = (name: string) => params.get(`${slot}.${name}`)?.value ?? 0;
  const names = ["type", "cutoff", "resonance", "character", "mix"];
  const set = names.map(value).join(" ");
  // While a note sounds, the curve is asked for again as modulation moves it.
  const moved = useSyncExternalStore(live.subscribe, () => names.map((n) => live.get(`${slot}.${n}`)).join(" "));
  const graph = useRef<SVGSVGElement>(null);
  const { width, height } = useSize(graph, 280, 120);
  const db = useSyncExternalStore(responses.subscribe, () => responses.get().get(slot));
  const cutoff = value("cutoff");
  const now = useSyncExternalStore(live.subscribe, () => live.get(`${slot}.cutoff`));

  const asked = useRef(0);
  useEffect(() => {
    if (!connected) return;
    const ask = () => {
      asked.current = performance.now();
      viewFilter(slot);
    };
    const wait = asked.current + EVERY - performance.now();
    if (wait <= 0) return ask();
    // The last change is always asked about, a moment later.
    const later = setTimeout(ask, wait);
    return () => clearTimeout(later);
  }, [slot, set, moved, connected]);

  const y = (gain: number) => ((TOP - Math.min(TOP, Math.max(BOTTOM, gain))) / (TOP - BOTTOM)) * height;
  const line = db
    ?.map((gain, i) => `${i ? "L" : "M"}${((i / (db.length - 1)) * width).toFixed(1)} ${y(gain).toFixed(1)}`)
    .join("");

  const x = (hz: number) => across(hz) * width;
  const heard = now ?? cutoff;
  // The label stays inside the picture at either end.
  const end = x(heard) > width - 64;

  return (
    <svg ref={graph} className="response" role="img" aria-label={`response of ${slot}`}>
      {[
        [100, "bass"],
        [1000, "mid"],
        [8000, "treble"],
      ].map(([hz, name]) => (
        <g key={name} className="axis">
          <line x1={x(Number(hz))} x2={x(Number(hz))} y1={0} y2={height} />
          <text x={x(Number(hz)) + 3} y={height - 4}>
            {name}
          </text>
        </g>
      ))}
      {line && (
        <>
          <path className="area" d={`${line}L${width} ${height}L0 ${height}Z`} />
          <path className="curve" d={line} />
        </>
      )}
      {/* Where the knob is set, while modulation has the cutoff somewhere else. */}
      {now !== undefined && <line className="set" x1={x(cutoff)} x2={x(cutoff)} y1={0} y2={height} />}
      <line
        className={now === undefined ? "cutoff" : "cutoff moving"}
        x1={x(heard)}
        x2={x(heard)}
        y1={0}
        y2={height}
      />
      <text
        className="reading"
        x={x(heard) + (end ? -5 : 5)}
        y={12}
        textAnchor={end ? "end" : "start"}
      >
        {hertz(heard)}
      </text>
    </svg>
  );
}
