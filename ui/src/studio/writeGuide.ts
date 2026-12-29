// node writeGuide.ts <file>: writes the guide for programs that have not opened the page.
import { writeFileSync } from "node:fs";
import { manual } from "./guide.ts";

writeFileSync(process.argv[2]!, manual());
