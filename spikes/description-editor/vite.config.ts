import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// CANDIDATE picks what the page can load: `all` (default, functional tests), one candidate, or
// `none` (the harness alone, the baseline of the size measurement). Each build goes to
// dist-<CANDIDATE>. Port 1548 (not the product app's 1420, nor the Gantt spike's 1547) for both
// `vite` and `vite preview`.
const candidate = process.env.CANDIDATE ?? "all";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  resolve: { alias: { "@entry": path.resolve(__dirname, `src/entries/${candidate}.ts`) } },
  server: { port: 1548, strictPort: true },
  preview: { port: 1548, strictPort: true },
  build: { target: "es2022", outDir: `dist-${candidate}`, manifest: true },
});
