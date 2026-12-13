import { mkdirSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import path from "node:path";
import process from "node:process";
import type { TauriCapabilities, TauriServiceOptions } from "@wdio/tauri-service";
import { SevereServiceError } from "webdriverio";

// E2E tests against the built app in WebView2 (ADR-0013). `pnpm run e2e` builds the app with the
// `e2e` Cargo feature, which embeds the WebDriver server of tauri-plugin-wdio-webdriver, and then
// runs this config; @wdio/tauri-service starts the app and connects to that server.

const repoRoot = path.resolve(import.meta.dirname, "../..");
const appBinary = path.join(repoRoot, "target/debug/keel-desktop.exe");
// A WebView2 profile of the test run's own, so the run never shares one with an installed Keel.
const webviewDataDir = path.join(repoRoot, "target/e2e/webview2");
// The data directory of the app under test, fresh for every run. The app is always started with
// this as KEEL_DATA_DIR (below), whatever the caller's environment holds, so no run of the suite
// can open or create a workspace in the real data folder. The specs read the path from
// KEEL_E2E_DATA_DIR to check that the variable arrived.
const appDataDir = path.join(repoRoot, "target/e2e/data");
process.env.KEEL_E2E_DATA_DIR = appDataDir;

async function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      server.close(() =>
        typeof address === "object" && address !== null
          ? resolve(address.port)
          : reject(new Error("could not read the port of a free socket")),
      );
    });
  });
}

// A free port per run, so a Keel app left running by another run can never answer for this one.
// The launcher picks it; the workers inherit it through the environment.
process.env.KEEL_E2E_WEBDRIVER_PORT ??= String(await freePort());

const app: TauriCapabilities = {
  browserName: "tauri",
  "tauri:options": { application: appBinary },
};

const tauriService: TauriServiceOptions = {
  driverProvider: "embedded",
  embeddedPort: Number(process.env.KEEL_E2E_WEBDRIVER_PORT),
  startTimeout: 120_000,
  statusPollTimeout: 5_000,
  captureBackendLogs: true,
  env: { WEBVIEW2_USER_DATA_FOLDER: webviewDataDir, KEEL_DATA_DIR: appDataDir },
};

export const config: WebdriverIO.Config = {
  runner: "local",
  specs: ["./e2e/**/*.e2e.ts"],
  maxInstances: 1,
  capabilities: [app],
  services: [["@wdio/tauri-service", tauriService]],
  logLevel: "warn",
  outputDir: path.join(repoRoot, "target/e2e/logs"),
  waitforTimeout: 30_000,
  connectionRetryTimeout: 60_000,
  connectionRetryCount: 1,
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { ui: "bdd", timeout: 120_000 },

  onPrepare() {
    try {
      rmSync(webviewDataDir, { recursive: true, force: true });
      mkdirSync(webviewDataDir, { recursive: true });
      rmSync(appDataDir, { recursive: true, force: true });
      mkdirSync(appDataDir, { recursive: true });
    } catch (error) {
      throw new SevereServiceError(`could not reset the E2E profile and data folder: ${String(error)}`);
    }
  },
};
