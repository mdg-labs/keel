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

// The DHTMLX Gantt stylesheet declares its `Inter` faces on fonts.gstatic.com. The chart is set in
// the bundled font, but the webview holds a declared face against the content security policy
// whether or not it is used, and the app names no remote origin. The rules are dropped here, and the
// build fails when the stylesheet is not what this expects, so that an update of the library cannot
// bring a remote origin back unnoticed.
function noRemoteGanttFonts(): Plugin {
  const stylesheet = "/dhtmlx-gantt/codebase/dhtmlxgantt.css";
  const remoteFace = /@font-face\s*\{[^}]*url\(\s*["']?https:\/\/fonts\.gstatic\.com\/[^}]*\}/g;
  const remoteLoad = /(?:url\(|@import)\s*["']?(?:[a-z][a-z0-9+.-]*:)?\/\//i;
  const faces = 6;
  let seen = false;
  return {
    name: "keel:no-remote-gantt-fonts",
    // The policy is that of the built app: the dev server and the tests have none.
    apply: "build",
    enforce: "pre",
    transform(code, id) {
      if (!id.split("?")[0].endsWith(stylesheet)) return null;
      seen = true;
      const found = code.match(remoteFace)?.length ?? 0;
      if (found !== faces) {
        this.error(`${stylesheet} declares ${found} faces on fonts.gstatic.com, expected ${faces}`);
      }
      const local = code.replace(remoteFace, "");
      if (remoteLoad.test(local)) this.error(`${stylesheet} still loads from a remote origin`);
      return { code: local, map: null };
    },
    // A stylesheet that is no longer imported by this path was not checked.
    generateBundle() {
      if (!seen) this.error(`the build did not read ${stylesheet}, so its fonts were not checked`);
    },
  };
}

// https://vite.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss(), noRemoteGanttFonts()],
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
