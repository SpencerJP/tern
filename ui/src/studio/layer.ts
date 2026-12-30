// Something that is drawn on the timeline's rows in place of clips, such as automation. The timeline
// keeps the scrolling, the zoom, the ruler and the pointers, and hands on what is done to its rows.

import type { ComponentType, ReactNode } from "react";
import type { Colours } from "./draw";
import type { Lanes } from "./drawSong";
import type { SongState } from "./song";

export type LayerProps = {
  state: SongState;
  view: Lanes;
  /** The row of the track being worked on. */
  mine: number;
  /** What things snap to, in ticks, or 0, and one press of an arrow key. */
  grid: number;
  step: number;
};

/** What the timeline asks of it, always of the last one drawn. */
export type Layer = {
  /** How tall a row is where no list of tracks says so. */
  row: number;
  draw(pen: CanvasRenderingContext2D, colours: Colours): void;
  /** What a press does. `tap` may yet be a scroll, `held` follows the pointer, and `slid` does without
   * scrolling the timeline at its sides. Undefined if it is not on a row. */
  press(x: number, y: number, finger: boolean): "tap" | "held" | "slid" | "done" | undefined;
  /** A press that went nowhere. Says whether it was on a row. */
  tap(x: number, y: number, finger: boolean): boolean;
  /** Follows a pointer that has gone `far` enough to mean it. */
  move(x: number, y: number, far: boolean, fine: boolean): void;
  /** Lets go. `again` says whether it is the second press of two on one thing. */
  drop(again: (on: string) => boolean): void;
  cancel(): void;
  cursor(x: number, y: number): string | undefined;
  /** Whether the key was for it. */
  key(key: string, shift: boolean): boolean;
  /** What it is and how it is used, for those who cannot see it. */
  label: string;
};

export type LayerView = {
  /** Whether it is on show. */
  useOn: () => boolean;
  /** Runs in the timeline, whether it is on or not. */
  useLayer: (props: LayerProps) => Layer | undefined;
  /** Shows it, among the tools for clips. */
  Switch: ComponentType;
  /** Its own tools, in place of those. The last are the song's. */
  Tools: ComponentType<{ state: SongState; children: ReactNode }>;
  /** What is chosen in it, in words. */
  Status: ComponentType<{ state: SongState }>;
  /** How it is used, for the foot of the page. */
  hint: string;
};
