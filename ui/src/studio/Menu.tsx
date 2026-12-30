// What there is no room for, or is seldom wanted, under one button and in words.

import { type KeyboardEvent, type ReactNode, useContext, useEffect, useRef, useState } from "react";
import { Icon } from "../Icon";
import { InMenu } from "./controls";
import { broad } from "./screen";

/** How wide its list can be, and how near to the edge of the window. */
const [WIDEST, EDGE] = [280, 8];

/** `word` is on the button, or three dots are. A press inside shuts it, but for one within `Stay`. */
export function Menu({ says, word, children }: { says: string; word?: string; children: ReactNode }) {
  /** Where it opens, from the edges of the window. */
  const [at, setAt] = useState<{ right: number; top?: number; bottom?: number }>();
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const shut = () => {
    // What was pressed may have given it to something else.
    const { activeElement: on } = document;
    if (on === document.body || list.current?.contains(on)) button.current?.focus();
    setAt(undefined);
  };
  const open = () => {
    const box = button.current!.getBoundingClientRect();
    const right = Math.max(EDGE, Math.min(window.innerWidth - box.right, window.innerWidth - WIDEST - EDGE));
    const below = box.bottom < window.innerHeight * 0.6;
    setAt(below ? { right, top: box.bottom + 6 } : { right, bottom: window.innerHeight - box.top + 6 });
  };
  const isOpen = at !== undefined;
  const buttons = () => [...list.current!.querySelectorAll<HTMLElement>("button:not(:disabled), a")];
  useEffect(() => {
    if (isOpen) buttons()[0]?.focus();
  }, [isOpen]);
  const keys = (e: KeyboardEvent) => {
    const all = buttons();
    const from = all.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") shut();
    else if (e.key === "ArrowDown") all[(from + 1) % all.length]?.focus();
    else if (e.key === "ArrowUp") all.at(Math.max(from, 0) - 1)?.focus();
    else if (e.key !== "Enter" && e.key !== " " && e.key !== "Tab") return;
    // Or it would move notes as well, or play.
    e.stopPropagation();
    if (e.key.startsWith("Arrow")) e.preventDefault();
  };
  return (
    <div className="menu">
      <button
        type="button"
        ref={button}
        className="quiet"
        aria-label={says}
        aria-haspopup="true"
        aria-expanded={isOpen}
        title={says}
        onClick={() => (isOpen ? shut() : open())}
      >
        {word}
        {word ? (
          <Icon name="down" />
        ) : (
          <svg className="icon" viewBox="0 0 24 24" aria-hidden>
            <path d="M5 12h.01M12 12h.01M19 12h.01" />
          </svg>
        )}
      </button>
      {at && (
        <InMenu value={true}>
          <div className="shade" onClick={shut} />
          <div
            className="items"
            role="group"
            aria-label={says}
            ref={list}
            style={at}
            onKeyDown={keys}
            onClick={(e) => {
              const on = (e.target as Element).closest("button, a");
              if (on && !on.closest("[data-stay]")) shut();
            }}
          >
            {children}
          </div>
        </InMenu>
      )}
    </div>
  );
}

/** What says in the menu itself what came of a press. */
export const Stay = ({ children }: { children: ReactNode }) => (
  <div className="stay" data-stay>
    {children}
  </div>
);

/** The last tools of a bar, which are under one button where there is no room for them. */
export function Rest({ children }: { children: ReactNode }) {
  const inside = useContext(InMenu);
  if (broad.use() || inside) return children;
  return (
    <Menu says="More tools" word="Edit">
      {children}
    </Menu>
  );
}
