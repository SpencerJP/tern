import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installKeyboardRouting } from "./keyboard";
import "./style.css";

installKeyboardRouting();
createRoot(document.getElementById("root")!).render(<App />);
