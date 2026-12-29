import { createRoot } from "react-dom/client";
import { installKeyboardRouting } from "../keyboard";
import "../style.css";
import { installSecondFingerTaps } from "../touch";
import { followFrozen } from "./freeze";
import { complain, followSong, startSound } from "./player";
import { followKeys } from "./record";
import { loadCode } from "./song";
import { openLast } from "./songs";
import { Studio } from "./Studio";
import { installTern } from "./tern";
import "./studio.css";

async function openSaved() {
  await loadCode();
  followSong();
  followFrozen();
  return openLast();
}

async function open() {
  const opened = openSaved();
  installTern(opened);
  const lost = await opened;
  followKeys();
  installKeyboardRouting();
  installSecondFingerTaps();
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
