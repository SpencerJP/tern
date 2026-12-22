import { type PointerEvent as ReactPointerEvent, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { editTable, store, viewFrame } from "./connection";
import { clamp, follow } from "./drag";
import { Icon } from "./Icon";
import { title } from "./layout";

const WIDTH = 640;
const HEIGHT = 200;
const BARS = 120;

/** Where the pointer is in a picture, as 0 to 1 from its left and top. */
function place(box: DOMRect, x: number, y: number): [number, number] {
  return [clamp((x - box.left) / box.width, 0, 1), clamp((y - box.top) / box.height, 0, 1)];
}

/** Lets a drag paint values into a row of them, filling what a fast move skips. */
function paint(
  e: ReactPointerEvent<SVGSVGElement>,
  from: readonly number[],
  value: (y: number) => number,
  show: (values: number[]) => void,
  done: (values: number[]) => void,
) {
  const box = e.currentTarget.getBoundingClientRect();
  const values = [...from];
  let last: [number, number] | undefined;
  const put = (x: number, y: number) => {
    const [across, down] = place(box, x, y);
    const at = Math.min(values.length - 1, Math.floor(across * values.length));
    const to = value(down);
    const [was, before] = last ?? [at, to];
    for (let i = Math.min(at, was); i <= Math.max(at, was); i += 1) {
      values[i] = at === was ? to : before + ((to - before) * (i - was)) / (at - was);
    }
    last = [at, to];
    show([...values]);
  };
  put(e.clientX, e.clientY);
  follow(
    e,
    (_, __, now) => put(now.clientX, now.clientY),
    () => done(values),
  );
}

/** Draws a wavetable's frames, sets their harmonics and morphs between them. */
export function WaveEditor({ osc, close }: { osc: string; close: () => void }) {
  const { frames, revision, connected } = useSyncExternalStore(store.subscribe, store.get);
  const [wanted, setWanted] = useState(0);
  const found = frames.get(osc);
  /** What is being drawn, until the synth sends it back. */
  const [wave, setWave] = useState<number[] | null>(null);
  const [levels, setLevels] = useState<number[] | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => dialog.current?.showModal(), []);
  useEffect(() => {
    if (connected) viewFrame(osc, wanted);
  }, [osc, wanted, revision, connected]);
  useEffect(() => {
    setWave(null);
    setLevels(null);
  }, [found]);

  const samples = wave ?? found?.samples ?? [];
  const bars = levels ?? found?.harmonics ?? [];
  const at = found?.frame ?? 0;
  const count = found?.count ?? 1;
  const line = samples
    .map((v, i) => `${i ? "L" : "M"}${((i / samples.length) * WIDTH).toFixed(1)} ${(((1 - v) / 2) * HEIGHT).toFixed(1)}`)
    .join("");

  return (
    <dialog ref={dialog} className="waveedit" aria-label={`${title(osc)} wavetable editor`} onClose={close}>
      <header>
        <h2>{title(osc)} wavetable</h2>
        <button type="button" className="quiet" aria-label="previous frame" disabled={at === 0} onClick={() => setWanted(at - 1)}>
          <Icon name="back" />
        </button>
        <span>
          Frame {at + 1} of {count}
        </span>
        <button type="button" className="quiet" aria-label="next frame" disabled={at + 1 >= count} onClick={() => setWanted(at + 1)}>
          <Icon name="next" />
        </button>
        <button type="button" className="quiet shut" aria-label="Close" title="Close" onClick={close}>
          <Icon name="close" />
        </button>
      </header>
      <p>Draw one cycle</p>
      <svg
        className="draw"
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        preserveAspectRatio="none"
        role="img"
        aria-label="wave"
        onPointerDown={(e) =>
          paint(e, samples, (y) => 1 - 2 * y, setWave, (points) =>
            editTable(osc, { op: "draw", frame: at, points }),
          )
        }
      >
        <line x1={0} x2={WIDTH} y1={HEIGHT / 2} y2={HEIGHT / 2} />
        <path d={line} />
      </svg>
      <p>Harmonics, lowest first</p>
      <svg
        className="draw"
        viewBox={`0 0 ${WIDTH} ${BARS}`}
        preserveAspectRatio="none"
        role="img"
        aria-label="harmonics"
        onPointerDown={(e) =>
          paint(e, bars, (y) => 1 - y, setLevels, (next) =>
            editTable(osc, { op: "harmonics", frame: at, levels: next }),
          )
        }
      >
        {bars.map((level, i) => (
          <rect
            key={i}
            x={(i * WIDTH) / bars.length + 2}
            y={(1 - level) * BARS}
            width={WIDTH / bars.length - 4}
            height={Math.max(level * BARS, 1)}
          />
        ))}
      </svg>
      <footer>
        <button
          type="button"
          onClick={() => {
            editTable(osc, { op: "copy", frame: at });
            setWanted(at + 1);
          }}
        >
          Copy frame
        </button>
        <button
          type="button"
          disabled={count < 2}
          onClick={() => {
            editTable(osc, { op: "remove", frame: at });
            setWanted(Math.max(0, at - 1));
          }}
        >
          Remove frame
        </button>
        <span>Morph into</span>
        {[16, 64].map((steps) => (
          <button
            key={steps}
            type="button"
            disabled={count < 2}
            onClick={() => editTable(osc, { op: "morph", count: steps })}
          >
            {steps} frames
          </button>
        ))}
      </footer>
      <small>Undo, at the top of the window, takes back an edit after closing.</small>
    </dialog>
  );
}
