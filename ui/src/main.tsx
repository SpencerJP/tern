import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installKeyboardRouting } from "./keyboard";
import "./style.css";
import { installSecondFingerTaps } from "./touch";

installKeyboardRouting();
installSecondFingerTaps();
createRoot(document.getElementById("root")!).render(<App />);
