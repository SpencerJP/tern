// Every feature there is. Taking out a line and its folder takes the feature out of the page, which
// `cargo xtask studio --without <feature>` does to try it.

import type { Feature } from "../feature";
import { automation } from "./automation/feature";
import { drums } from "./drums/feature";
import { effects } from "./effects/feature";
import { reference } from "./reference/feature";
import { variations } from "./variations/feature";

export const features: readonly Feature[] = [
  automation,
  drums,
  effects,
  reference,
  variations,
];
