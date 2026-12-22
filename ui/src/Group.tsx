import type { CSSProperties, ReactNode } from "react";
import { Icon } from "./Icon";
import { Control } from "./Knob";
import type { Group } from "./layout";

/** A few controls that belong together. Wider groups get more of the row. */
export function Controls({ group, children }: { group: Group; children?: ReactNode }) {
  const weight = group.members.reduce((sum, { param }) => {
    if (!param.choices.length) return sum + 1;
    return sum + (param.choices.length > 5 ? 4 : param.choices.length > 2 ? 2 : 1);
  }, 0);
  return (
    <div className="group" data-group={group.title} style={{ "--weight": weight } as CSSProperties}>
      {group.title && (
        <h3>
          {group.icon && <Icon name={group.icon} />}
          {group.title}
        </h3>
      )}
      {children}
      <div className="controls">
        {group.members.map(({ param, label }) => (
          <Control key={param.id} param={param} label={label} />
        ))}
      </div>
    </div>
  );
}
