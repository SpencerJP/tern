import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

// Lets `cargo xtask dev` tell this checkout's server from another worktree's.
const reportFolder: Plugin = {
  name: "tern-folder",
  configureServer(server) {
    server.middlewares.use("/__tern_folder", (request, response) => {
      // The path on disk is for this computer only.
      const local = ["127.0.0.1", "::1"].includes(request.socket.remoteAddress ?? "");
      response.statusCode = local ? 200 : 403;
      response.end(local ? server.config.root : "");
    });
  },
};

// `cargo xtask` chooses the port, because each worktree needs its own.
export default defineConfig({
  plugins: [react(), reportFolder],
  // Other devices can only reach it with `cargo xtask dev --lan`.
  server: { host: process.env.TERN_LAN ? "0.0.0.0" : "127.0.0.1", port: Number(process.env.TERN_VITE_PORT ?? 5173), strictPort: true },
});
