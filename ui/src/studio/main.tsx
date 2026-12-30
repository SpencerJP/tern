import { createRoot } from "react-dom/client";
import { installKeyboardRouting } from "../keyboard";
import { fontsReady } from "../fonts";
import "../style.css";
import { installSecondFingerTaps } from "../touch";
import { useOnly } from "./feature";
import { features } from "./features";
import { followFrozen } from "./freeze";
import { addGuides } from "./guide";
import { followMatched } from "./matching";
import { complain, followSong, startSound } from "./player";
import { followKeys } from "./record";
import { loadCode } from "./song";
import { openLast, openLinked, saying } from "./songs";
import { Studio } from "./Studio";
import { followSteps } from "./undoing";
import { installTern } from "./tern";
import "./studio.css";

useOnly(features);
addGuides(features);

async function openSaved() {
  await loadCode();
  followSong();
  followSteps();
  followFrozen();
  for (const { start } of features) start?.();
  followMatched((error) => complain(`could not match: ${saying(error)}`));
  const lost = await openLast();
  return (await openLinked()) || lost;
}

async function open() {
  const opened = openSaved();
  installTern(opened);
  const lost = await opened;
  await fontsReady;
  followKeys();
  installKeyboardRouting();
  installSecondFingerTaps();
  // A link that is pasted while the page is open.
  window.addEventListener("hashchange", () => {
    void openLinked().then((wrong) => wrong && complain(wrong));
  });
  const begin = async () => {
    await startSound();
    if (lost) complain(lost);
  };
  createRoot(document.getElementById("root")!).render(<Studio onStart={begin} />);
}

open().catch((error: unknown) => {
  const says = error instanceof Error ? error.message : String(error);
  document.body.textContent = `The studio could not open: ${says}`;
});
