import { defineConfig } from "vite";
import preact from "@preact/preset-vite";

// `npm run dev` proxies the API to a running `gaivota` on :8080.
export default defineConfig({
  plugins: [preact()],
  server: {
    proxy: {
      "/ws": { target: "ws://127.0.0.1:8080", ws: true },
      "/tiles": "http://127.0.0.1:8080",
      "/files": "http://127.0.0.1:8080",
    },
  },
  build: { outDir: "dist", emptyOutDir: true, chunkSizeWarningLimit: 2000 },
});
