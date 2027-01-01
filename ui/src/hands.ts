// Who a knob talks to. It is the synth on show, unless something around it says otherwise.

import { createContext } from "react";
import { beginEdit, edit, editOnce, endEdit, live } from "./connection";

export type Hand = {
  /** Around the edits of one drag, which are one step to undo. */
  beginEdit: (id: string) => void;
  edit: (id: string, value: number) => void;
  endEdit: (id: string) => void;
  /** All three at once. */
  editOnce: (id: string, value: number) => void;
  /** Where a knob is moved to by something else, if it is. */
  live: { subscribe: (listener: () => void) => () => void; get: (id: string) => number | undefined };
};

export const Hands = createContext<Hand>({ beginEdit, edit, endEdit, editOnce, live });
