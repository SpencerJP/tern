import {
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { playing } from "./connection";
import { follow } from "./drag";
import { Icon, type IconName } from "./Icon";
import { title } from "./layout";
import { colour, connectRoute } from "./routes";

type Props = {
  sources: readonly string[];
  changed: ReadonlySet<string>;
  onOpen: (source: string) => void;
};
type Held = { source: string; x: number; y: number; fromX: number; fromY: number };

const ICONS: Record<string, IconName> = { env: "env", lfo: "lfo", macro: "macro" };

const target = (x: number, y: number) => document.elementFromPoint(x, y)?.closest("[data-mod]");
const tint = (source: string) => ({ "--accent": colour(source) }) as CSSProperties;

/**
 * Every modulation source. Drag one onto a knob to connect it. This follows the pointer itself,
 * as the browser's own dragging is unreliable inside a plugin window.
 */
export function Sources({ sources, changed, onOpen }: Props) {
  const [held, setHeld] = useState<Held | null>(null);
  // Each envelope and LFO shows how far up it is, on whatever page. Set on the page directly, as
  // it changes many times a second.
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const draw = () => {
      for (const button of row.current?.querySelectorAll<HTMLElement>("[aria-label]") ?? []) {
        const source = button.getAttribute("aria-label");
        // The first is the newest voice's.
        const head = playing.get().find((h) => h.source === source);
        button.style.setProperty("--level", String(head?.level ?? 0));
      }
    };
    draw();
    return playing.subscribe(draw);
  }, []);

  // Numbered sources share a name: "Env" and then 1 to 4. The rest, which are played, stand alone.
  const kinds = new Map<string, string[]>();
  for (const source of sources) {
    const kind = /\d$/.test(source) ? source.replace(/\d+$/, "") : "";
    kinds.set(kind, [...(kinds.get(kind) ?? []), source]);
  }

  const drag = (source: string) => (e: ReactPointerEvent) => {
    const [startX, startY] = [e.clientX, e.clientY];
    const box = e.currentTarget.getBoundingClientRect();
    const [fromX, fromY] = [box.left + box.width / 2, box.bottom];
    let over: Element | null | undefined;
    let far = false;
    follow(
      e,
      (dx, dy) => {
        far ||= Math.hypot(dx, dy) > 4;
        if (!far) return;
        document.body.classList.add("wiring");
        document.body.style.setProperty("--wire", colour(source));
        const [x, y] = [startX + dx, startY + dy];
        over?.classList.remove("over");
        over = target(x, y);
        over?.classList.add("over");
        setHeld({ source, x, y, fromX, fromY });
      },
      (end) => {
        document.body.classList.remove("wiring");
        over?.classList.remove("over");
        setHeld(null);
        // The browser took the gesture over, to scroll the row sideways.
        if (end.type === "pointercancel") return;
        const dst = over?.getAttribute("data-mod");
        if (dst) connectRoute(source, dst);
        else if (!far) onOpen(source);
      },
    );
  };

  const middle = held && (held.fromY + held.y) / 2;
  return (
    <div ref={row} className="sources" aria-label="Modulation sources: drag one onto a knob">
      <span className="hint">Drag onto a knob</span>
      {[...kinds].map(([kind, members]) => (
        <div key={kind} className="kind" style={tint(members[0] ?? "")}>
          <Icon name={ICONS[kind] ?? "played"} />
          {kind && <span>{title(kind)}</span>}
          {members.map((source) => (
            <button
              key={source}
              type="button"
              aria-label={source}
              className={changed.has(source) ? "changed" : undefined}
              title={`${title(source)}${changed.has(source) ? ", changed or in use" : ""}. Drag onto a knob, or click to open.`}
              onPointerDown={drag(source)}
            >
              {kind ? source.slice(kind.length) : title(source)}
            </button>
          ))}
        </div>
      ))}
      {held && (
        <div className="wire" style={tint(held.source)}>
          <svg aria-hidden>
            <path
              d={`M ${held.fromX} ${held.fromY} C ${held.fromX} ${middle} ${held.x} ${middle} ${held.x} ${held.y}`}
            />
          </svg>
          <span className="held" style={{ left: held.x, top: held.y }}>
            {title(held.source)}
          </span>
        </div>
      )}
    </div>
  );
}
