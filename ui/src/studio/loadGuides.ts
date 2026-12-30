// For Node: has the guide take in what the features say, whose own code only a browser can run.

import { existsSync, readdirSync } from "node:fs";
import { addGuides, type Guide } from "./guide.ts";

const folder = new URL("./features/", import.meta.url);
const ids = readdirSync(folder).filter((id) => existsSync(new URL(`${id}/guide.ts`, folder)));
const read = async (id: string) => {
  const { guide } = (await import(new URL(`${id}/guide.ts`, folder).href)) as { guide: Guide };
  return { id, guide };
};
addGuides(await Promise.all(ids.map(read)));
