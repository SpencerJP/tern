import { createRoot } from "react-dom/client";
import { start } from "../connection";
import { installKeyboardRouting } from "../keyboard";
import "../style.css";
import { installSecondFingerTaps } from "../touch";
import { type Files, readFiles, setAside } from "./files";
import { complain, followSong, socket, startSound } from "./player";
import { followKeys } from "./record";
import { loadSong, song } from "./song";
import { Studio } from "./Studio";
import "./studio.css";

async function open() {
  let lost = "";
  const files: Files = await readFiles().catch(() => {
    lost = "this browser will not keep anything";
    return { song: undefined, patches: new Map() };
  });
  try {
    await loadSong(files.song);
  } catch (error) {
    // With no song at all, the page itself is broken.
    if (!song.get() || files.song === undefined) throw error;
    await setAside(files.song).catch(() => {});
    lost = "the saved song could not be read, so this is a new one; the old one was put aside";
  }
  followSong();
  followKeys();
  start(() => socket);
  installKeyboardRouting();
  installSecondFingerTaps();
  const begin = async () => {
    await startSound(files.patches);
    if (lost) complain(lost);
  };
  createRoot(document.getElementById("root")!).render(<Studio onStart={begin} />);
}

open().catch((error: unknown) => {
  const says = error instanceof Error ? error.message : String(error);
  document.body.textContent = `The studio could not open: ${says}`;
});
