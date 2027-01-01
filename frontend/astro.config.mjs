import { defineConfig } from "astro/config";

export default defineConfig({
  server: { host: "127.0.0.1", port: 3000 },
  devToolbar: { enabled: false },
  // The backend checks Host, so the proxy presents its own; the dev origin is on its allow list.
  vite: { server: { proxy: { "/api": { target: "http://127.0.0.1:8000", changeOrigin: true } } } },
});
