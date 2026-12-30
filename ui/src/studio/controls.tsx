// Small parts that several of the studio's panels are made of.

import { createContext, useContext, useState } from "react";

/** Whether what is drawn is in a menu, where a button says in words what it does. */
export const InMenu = createContext(false);

/** A number to type, or to step with the arrows. */
export function Field(props: {
  says: string;
  unit: string;
  className: string;
  value: number;
  /** What it must be above, and how far an arrow key moves it. */
  above?: number;
  step?: number;
  onChange: (to: number) => void;
}) {
  const { says, unit, className, value, above = 0, step = 1, onChange } = props;
  const [typed, setTyped] = useState<string | null>(null);
  const set = (to: number) => {
    setTyped(null);
    if (Number.isFinite(to) && to > above && to !== value) onChange(to);
  };
  const shown = String(Math.round(value * 100) / 100);
  return (
    <label className={className}>
      <input
        aria-label={says}
        title={says}
        inputMode="decimal"
        value={typed ?? shown}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={() => typed !== null && set(Number.parseFloat(typed))}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") setTyped(null);
          else if (e.key === "ArrowUp") set(value + step);
          else if (e.key === "ArrowDown") set(value - step);
          else return;
          e.preventDefault();
        }}
      />
      {unit}
    </label>
  );
}

export const SHAPES = {
  play: "M7 4v16l13-8z",
  stop: "M6 6h12v12H6z",
  record: "M12 19a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
  metronome: "M9 3h6l4 18H5L9 3ZM7 15h10M12 15l6-10",
  loop: "M17 2l4 4-4 4M21 6H7a4 4 0 0 0-4 4v1M7 22l-4-4 4-4M3 18h14a4 4 0 0 0 4-4v-1",
  draw: "M4 20l1-5L16 4l4 4L9 19l-5 1Z",
  select: "M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M11 4h2M11 20h2M4 11v2M20 11v2",
  copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  paste: "M8 5H5v15h14V5h-3M9 3h6v4H9zM12 11v6M9 14h6",
  duplicate: "M3 8h8v8H3zM15 8h6v8h-6M13 12h.01",
  quantise: "M5 3v18M12 3v18M19 3v18M5 8h5M12 15h5",
  split: "M12 3v18M8 8l-4 4 4 4M16 8l4 4-4 4",
  around: "M4 5v14M20 5v14M4 9h16M8 15h8",
  velocity: "M5 20v-7M10 20V6M15 20v-9M20 20V4",
  automation: "M3 18l5-9 6 5 7-10M8 9h.01M14 14h.01",
  tempo: "M6 3v18M6 4h12l-3 4 3 4H6",
  wave: "M3 12h2l2-7 4 15 3-11 2 5h5",
  light: "M13 2L5 14h6l-1 8 8-12h-6l1-8Z",
  up: "M12 19V5M6 11l6-6 6 6",
  down: "M12 5v14M6 13l6 6 6-6",
  freeze: "M12 2v20M3.3 7l17.4 10M20.7 7L3.3 17",
  remove: "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13",
  add: "M12 5v14M5 12h14",
  clear: "M6 6l12 12M18 6L6 18",
  zoom: "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13ZM15.5 15.5L21 21M8 10.5h5",
  point: "M3 17l7-7 11 5M10 10h.01M17 3v6M14 6h6",
};

/** A button that is only a picture, or a picture and a word. `on` makes it a switch. */
export function Press(props: {
  shape: keyof typeof SHAPES;
  says: string;
  /** Its shortcut. */
  hotkey?: string;
  word?: string;
  on?: boolean;
  className?: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  const { shape, says, hotkey, word, on, className = "", disabled, onClick } = props;
  const words = useContext(InMenu);
  return (
    <button
      type="button"
      className={`press quiet ${className}`}
      aria-label={says}
      aria-pressed={on}
      title={hotkey ? `${says} (${hotkey})` : says}
      disabled={disabled}
      onClick={onClick}
    >
      <svg className="icon" viewBox="0 0 24 24" aria-hidden>
        <path d={SHAPES[shape]} />
      </svg>
      {words ? <span>{says}</span> : word && <span>{word}</span>}
      {words && hotkey && <kbd>{hotkey}</kbd>}
    </button>
  );
}
