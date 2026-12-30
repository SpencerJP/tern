import { createRoot } from "react-dom/client";
import { App } from "./App";
import { inPage, plugin, type Socket, start } from "./connection";
import { fontsReady } from "./fonts";
import { installKeyboardRouting } from "./keyboard";
import { PageSocket } from "./page";
import "./style.css";
import { installSecondFingerTaps } from "./touch";

// A WebSocket's handlers also take the event, which nothing here uses.
const open = () => (inPage ? new PageSocket() : plugin.url && new WebSocket(plugin.url)) as Socket;

start(() => open() || undefined);
installKeyboardRouting();
installSecondFingerTaps();
void fontsReady.then(() => createRoot(document.getElementById("root")!).render(<App />));
