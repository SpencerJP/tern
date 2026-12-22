import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

// Lets `cargo xtask dev` tell this checkout's server from another worktree's.
const reportFolder: Plugin = {
  name: "tern-folder",
  configureServer(server) {
    server.middlewares.use("/__tern_folder", (_, response) => response.end(server.config.root));
  },
};

// `cargo xtask` chooses the port, because each worktree needs its own.
export default defineConfig({
  plugins: [react(), reportFolder],
  server: { host: "127.0.0.1", port: Number(process.env.TERN_VITE_PORT ?? 5173), strictPort: true },
});
