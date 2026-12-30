// Tools that more than one of the studio's toolbars has.

import { Icon } from "../Icon";
import { attempt } from "./actions";
import { Field } from "./controls";
import type { ClipInfo } from "./generated/song";

/** What to snap to. */
export function Snap(props: {
  says: string;
  options: readonly (readonly [string, number])[];
  value: number;
  onChange: (ticks: number) => void;
}) {
  return (
    <select
      aria-label={props.says}
      title={props.says}
      value={props.value}
      onChange={(e) => {
        props.onChange(Number(e.target.value));
        // Letters would go on choosing from it instead of playing notes.
        e.target.blur();
      }}
    >
      {props.options.map(([name, ticks]) => (
        <option key={ticks} value={ticks}>
          {name}
        </option>
      ))}
    </select>
  );
}

export const Delete = ({ disabled, onClick }: { disabled: boolean; onClick: () => void }) => (
  <button
    type="button"
    className="quiet"
    aria-label="Delete"
    title="Delete (Del)"
    disabled={disabled}
    onClick={onClick}
  >
    <Icon name="remove" />
  </button>
);

/** How much of a clip repeats. */
export function Loop({ clip, bar }: { clip: ClipInfo; bar: number }) {
  const to = (loop: number, fill: boolean) =>
    attempt({ type: "clip.loop", clip: clip.id, loop: Math.max(30, Math.round(loop)), fill });
  return (
    <>
      <Field
        says="How many bars of this clip repeat"
        unit="bars"
        className="bars"
        value={clip.loop / bar}
        onChange={(bars) => to(bars * bar, false)}
      />
      <button
        type="button"
        className="quiet"
        aria-label="Double the clip's loop, with its notes"
        title="Double the clip's loop, with its notes"
        onClick={() => to(clip.loop * 2, true)}
      >
        ×2
      </button>
    </>
  );
}
