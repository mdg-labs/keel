import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig, type Plugin } from "vitest/config";

const host = process.env.TAURI_DEV_HOST;

// Vite keeps the bundled dependencies of the component tests in `node_modules/.vite/vitest/` and
// reuses them while the lockfile and the optimizer config are unchanged, without scanning the
// sources again. A commit that imports a dependency entry the cache lacks then makes Vite bundle it
// while the tests run and reload the page under them, and the tests see two copies of React.
// Vite includes the plugin names in the hash it checks the cache against, so a plugin named after
// the bare imports of the sources drops the cache whenever that set changes, before any test runs.
function dependencyImports(): Plugin {
  const specifiers = new Set<string>();
  const srcDir = path.resolve(import.meta.dirname, "src");
  for (const entry of readdirSync(srcDir, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile() || !/\.tsx?$/.test(entry.name)) continue;
    const source = readFileSync(path.join(entry.parentPath, entry.name), "utf8");
    for (const match of source.matchAll(/(?:from|import)\s*\(?\s*["']([^"'./][^"']*)["']/g)) {
      specifiers.add(match[1]);
    }
  }
  const hash = createHash("sha1").update([...specifiers].sort().join("\n")).digest("hex");
  return { name: `keel:dependency-imports-${hash.slice(0, 12)}` };
}

// https://vite.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "src"),
    },
  },

  // Vite options tailored for Tauri development, applied in `tauri dev` and `tauri build`.
  //
  // 1. Keep Vite from obscuring Rust errors.
  clearScreen: false,
  // 2. Tauri expects a fixed port and fails when it is taken.
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. Do not watch the Rust crate.
      ignored: ["**/src-tauri/**"],
    },
  },

  // Component tests (*.test.tsx) run in headless Chromium and pure unit tests (*.test.ts) in node
  // (ADR-0013). Chromium comes from `pnpm exec playwright install chromium`.
  //
  // Screenshot tests (*.screenshot.test.tsx, `toMatchScreenshot`) compare against baselines in
  // `__screenshots__/` next to the test, named per platform. `update: "none"` makes a missing
  // baseline fail the test and write nothing into the tree, whatever the environment; only
  // `--update`, which the recording job passes (`pnpm run screenshots:record`), writes baselines.
  // Failure artifacts (actual and diff images) go to `node_modules/` instead of the repository.
  test: {
    update: "none",
    attachmentsDir: "node_modules/.vitest-attachments",
    projects: [
      {
        extends: true,
        test: {
          name: "unit",
          environment: "node",
          include: ["src/**/*.test.ts", "e2e/support/**/*.test.ts"],
          setupFiles: ["src/test/node-window.ts"],
        },
      },
      {
        extends: true,
        // The root `server.strictPort` is for Tauri's dev server on 1420. Vitest starts the browser
        // test server on 23315 through the same option, so two runs on one machine would collide;
        // not strict, the second run takes the next free port.
        server: { strictPort: false },
        plugins: [dependencyImports()],
        test: {
          name: "components",
          include: ["src/**/*.test.tsx"],
          globalSetup: ["src/test/require-chromium.ts"],
          setupFiles: ["src/test/app-styles.ts"],
          browser: {
            enabled: true,
            headless: true,
            screenshotFailures: false,
            // A fixed viewport keeps screenshots the same size on every machine.
            viewport: { width: 640, height: 480 },
            provider: playwright(),
            instances: [{ browser: "chromium" }],
          },
        },
      },
    ],
  },
});
