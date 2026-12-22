import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// `cargo xtask` chooses the port, because each worktree needs its own.
export default defineConfig({
  plugins: [react()],
  server: { host: "127.0.0.1", port: Number(process.env.TERN_VITE_PORT ?? 5173), strictPort: true },
});
