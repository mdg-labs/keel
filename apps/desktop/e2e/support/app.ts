import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { closeSync, mkdirSync, mkdtempSync, openSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import path from "node:path";
import { remote } from "webdriverio";

// The app under test, started by the specs themselves. A spec file runs against an app of its own,
// with a data folder of its own that is removed afterwards, and it can end the app and start it
// again on the same folder to see what was kept. The app is the build `pnpm run e2e` makes, with
// the `e2e` Cargo feature that embeds a WebDriver server; it opens that server on the port in
// TAURI_WEBDRIVER_PORT. The service in wdio.conf.ts starts an app of its own for the default
// session (the smoke spec); an app started here shares nothing with it: another port, another
// data folder, another WebView2 profile.

const repoRoot = path.resolve(import.meta.dirname, "../../../..");
const appBinary = path.join(repoRoot, "target/debug/keel-desktop.exe");
const scratchRoot = path.join(repoRoot, "target/e2e/specs");
const logRoot = path.join(repoRoot, "target/e2e/logs");

/** Where the screenshots of failing specs are written; the `windows` CI job uploads this folder. */
export const SCREENSHOT_DIR = path.join(repoRoot, "target/e2e/screenshots");

const START_TIMEOUT_MS = 120_000;

export async function freePort(): Promise<number> {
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

async function serverIsUp(port: number): Promise<boolean> {
  try {
    const response = await fetch(`http://127.0.0.1:${port}/status`, {
      signal: AbortSignal.timeout(2_000),
    });
    return response.ok;
  } catch {
    return false;
  }
}

/** A running app process and the WebDriver server it embeds. */
type Process = { child: ChildProcess; port: number; exited: Promise<void> };

async function startProcess(dataDir: string, profileDir: string, logName: string): Promise<Process> {
  const port = await freePort();
  mkdirSync(logRoot, { recursive: true });
  const log = openSync(path.join(logRoot, `${logName}.log`), "a");
  let child: ChildProcess;
  try {
    child = spawn(appBinary, [], {
      // Every variable the app reads is set here, so no run can open a workspace in the folder a
      // caller's environment names.
      env: {
        ...process.env,
        KEEL_DATA_DIR: dataDir,
        WEBVIEW2_USER_DATA_FOLDER: profileDir,
        TAURI_WEBDRIVER_PORT: String(port),
      },
      stdio: ["ignore", log, log],
    });
  } finally {
    closeSync(log);
  }
  const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
  let failure: Error | null = null;
  child.once("error", (error) => {
    failure = error;
  });
  child.once("exit", (code) => {
    failure ??= new Error(`the app exited with code ${String(code)} before its WebDriver server was up`);
  });
  const deadline = Date.now() + START_TIMEOUT_MS;
  while (!(await serverIsUp(port))) {
    if (failure !== null) throw failure;
    if (Date.now() > deadline) {
      await stopProcess({ child, port, exited });
      throw new Error(`the app's WebDriver server did not answer on port ${port} in time`);
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  return { child, port, exited };
}

/** Ends the process this module started, by its PID, and waits until it is gone. */
async function stopProcess({ child, exited }: Process): Promise<void> {
  if (child.exitCode !== null || child.pid === undefined) return;
  if (process.platform === "win32") {
    // /T takes the WebView2 processes the app started with it.
    try {
      execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
    } catch {
      // It may have exited on its own between the check and the call; `exited` tells.
    }
  } else {
    child.kill("SIGKILL");
  }
  await exited;
}

/** The app window, and what ends and restarts it. */
export type App = {
  /** The WebDriver session of the app; the page helpers take it. */
  browser: WebdriverIO.Browser;
  /** The data folder of this app, as KEEL_DATA_DIR gave it. */
  dataDir: string;
  /** Ends the app and starts it again on the same data folder; `browser` is a new session. */
  restart: () => Promise<void>;
  /** Ends the app and removes its data folder. */
  close: () => Promise<void>;
};

// Kept on globalThis, so that the config's hook and the specs see the same apps however each is loaded.
const live = ((globalThis as { __keelE2eApps?: Set<App> }).__keelE2eApps ??= new Set<App>());

async function connect(port: number): Promise<WebdriverIO.Browser> {
  const browser = await remote({
    hostname: "127.0.0.1",
    port,
    logLevel: "warn",
    waitforTimeout: 30_000,
    connectionRetryTimeout: 60_000,
    connectionRetryCount: 1,
    capabilities: { browserName: "tauri" },
  });
  // Window handles are Tauri window labels.
  await browser.waitUntil(async () => (await browser.getWindowHandles()).includes("main"), {
    timeoutMsg: "the main window did not open",
  });
  await browser.switchToWindow("main");
  return browser;
}

/**
 * Starts the app on a new, empty data folder under `target/e2e/specs` and connects to it. The
 * folder is removed by `close`. `name` names the app's log.
 */
export async function startApp(name: string): Promise<App> {
  mkdirSync(scratchRoot, { recursive: true });
  const folder = mkdtempSync(path.join(scratchRoot, `${name}-`));
  const dataDir = path.join(folder, "data");
  const profileDir = path.join(folder, "webview2");
  mkdirSync(dataDir);
  mkdirSync(profileDir);

  let running: Process | null = null;
  let session: WebdriverIO.Browser | null = null;
  const stop = async () => {
    const ending = session;
    session = null;
    // A session that cannot be deleted belongs to an app that is going away anyway.
    await ending?.deleteSession().catch(() => undefined);
    const endingProcess = running;
    running = null;
    if (endingProcess) await stopProcess(endingProcess);
  };
  const start = async () => {
    running = await startProcess(dataDir, profileDir, name);
    try {
      session = await connect(running.port);
    } catch (error) {
      await stop();
      throw error;
    }
    app.browser = session;
  };

  const app: App = {
    browser: undefined as unknown as WebdriverIO.Browser,
    dataDir,
    restart: async () => {
      await stop();
      await start();
    },
    close: async () => {
      live.delete(app);
      await stop();
      // WebView2 processes can hold the profile for a moment after the app is gone.
      rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    },
  };
  live.add(app);
  try {
    await start();
  } catch (error) {
    await app.close();
    throw error;
  }
  return app;
}

/** Writes a screenshot of every running app, named after `title`, and returns the files. */
export async function saveScreenshots(title: string): Promise<string[]> {
  mkdirSync(SCREENSHOT_DIR, { recursive: true });
  const safe = safeName(title);
  const written: string[] = [];
  for (const app of live) {
    const file = path.join(SCREENSHOT_DIR, `${safe}-${written.length + 1}.png`);
    await app.browser.saveScreenshot(file);
    written.push(file);
  }
  return written;
}

/** Writes a screenshot of the default session's window, the one the service's app has. */
export async function saveDefaultScreenshot(title: string): Promise<void> {
  const { browser } = await import("@wdio/globals");
  mkdirSync(SCREENSHOT_DIR, { recursive: true });
  await browser.saveScreenshot(path.join(SCREENSHOT_DIR, `${safeName(title)}-default.png`));
}

function safeName(title: string): string {
  return title.replace(/[^A-Za-z0-9._-]+/g, "-").slice(0, 120);
}
