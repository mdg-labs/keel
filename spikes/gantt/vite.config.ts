import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Port 1547 (not the product app's 1420) for both `vite` and `vite preview`; the spike shell's
// devUrl points here.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1547, strictPort: true },
  preview: { port: 1547, strictPort: true },
  build: {
    target: "es2022",
    manifest: true,
    rolldownOptions: {
      output: {
        // date-fns gets its own chunk so its share of SVAR's added size can be measured.
        codeSplitting: { groups: [{ name: "date-fns", test: /node_modules[\/]\.pnpm[\/]date-fns@/ }] },
      },
    },
  },
});
