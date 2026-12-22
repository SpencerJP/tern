import { useState } from "react";
import { follow } from "./drag";
import { colour, connectRoute } from "./routes";

type Props = { sources: readonly string[]; onOpen: (source: string) => void };

const target = (x: number, y: number) => document.elementFromPoint(x, y)?.closest("[data-mod]");

/**
 * Every modulation source. Drag one onto a knob to connect it. This follows the pointer itself,
 * as the browser's own dragging is unreliable inside a plugin window.
 */
export function Sources({ sources, onOpen }: Props) {
  const [held, setHeld] = useState<{ source: string; x: number; y: number } | null>(null);

  return (
    <div className="sources" aria-label="Modulation sources: drag one onto a knob">
      <span>Drag onto a knob:</span>
      {sources.map((source) => (
        <button
          key={source}
          type="button"
          style={{ borderColor: colour(source) }}
          onPointerDown={(e) => {
            const [startX, startY] = [e.clientX, e.clientY];
            let over: Element | null | undefined;
            let far = false;
            follow(
              e,
              (dx, dy) => {
                far ||= Math.hypot(dx, dy) > 4;
                if (!far) return;
                document.body.classList.add("wiring");
                const [x, y] = [startX + dx, startY + dy];
                over?.classList.remove("over");
                over = target(x, y);
                over?.classList.add("over");
                setHeld({ source, x, y });
              },
              () => {
                document.body.classList.remove("wiring");
                over?.classList.remove("over");
                setHeld(null);
                const dst = over?.getAttribute("data-mod");
                if (dst) connectRoute(source, dst);
                else if (!far) onOpen(source);
              },
            );
          }}
        >
          {source}
        </button>
      ))}
      {held && (
        <span className="held" style={{ left: held.x, top: held.y, color: colour(held.source) }}>
          {held.source}
        </span>
      )}
    </div>
  );
}
