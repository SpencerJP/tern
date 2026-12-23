import { useEffect, useRef, useSyncExternalStore } from "react";
import { live, store, viewFilter } from "./connection";
import { useSize } from "./size";

/** The top and bottom of the picture, in dB. */
const TOP = 24;
const BOTTOM = -48;

/** What a filter lets through: low frequencies on the left, loud at the top. */
export function FilterView({ slot }: { slot: string }) {
  const { params, responses, connected } = useSyncExternalStore(store.subscribe, store.get);
  const value = (name: string) => params.get(`${slot}.${name}`)?.value ?? 0;
  const names = ["type", "cutoff", "resonance", "character", "mix"];
  const set = names.map(value).join(" ");
  // While a note sounds, the curve is asked for again as modulation moves it.
  const moved = useSyncExternalStore(live.subscribe, () => names.map((n) => live.get(`${slot}.${n}`)).join(" "));
  const graph = useRef<SVGSVGElement>(null);
  const { width, height } = useSize(graph, 280, 120);
  const db = responses.get(slot);

  useEffect(() => {
    if (connected) viewFilter(slot);
  }, [slot, set, moved, connected]);

  const y = (gain: number) => ((TOP - Math.min(TOP, Math.max(BOTTOM, gain))) / (TOP - BOTTOM)) * height;
  const line = db
    ?.map((gain, i) => `${i ? "L" : "M"}${((i / (db.length - 1)) * width).toFixed(1)} ${y(gain).toFixed(1)}`)
    .join("");

  return (
    <svg ref={graph} className="response" role="img" aria-label={`response of ${slot}`}>
      {line && (
        <>
          <path className="area" d={`${line}L${width} ${height}L0 ${height}Z`} />
          <path className="curve" d={line} />
        </>
      )}
    </svg>
  );
}
