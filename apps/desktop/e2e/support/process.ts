import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { closeSync, mkdirSync, openSync } from "node:fs";
import { createServer } from "node:net";
import path from "node:path";

// Starting and ending the app process of a spec. The app embeds a WebDriver server that answers
// `/status` as soon as it listens, with `"ready": false` until a webview window exists. WebView2
// can still hold the profile of an app that was just ended; the new app then panics in its setup
// after the server has answered. So an app has started only when `/status` says it is ready, and a
// start that ends with the app exiting is tried again a bounded number of times.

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

/** A running app process and the WebDriver server it embeds. */
export type Process = { child: ChildProcess; port: number; exited: Promise<void> };

export type Launch = {
  /** The executable to start. */
  binary: string;
  args?: string[];
  /** Added to the environment of this process; `TAURI_WEBDRIVER_PORT` is set by the start. */
  env: Record<string, string>;
  /** The app's output goes to `<logRoot>/<logName>.log`, appended to. */
  logRoot: string;
  logName: string;
};

export type StartOptions = {
  /** How long an app that is still running may take to become ready. */
  timeoutMs?: number;
  pollMs?: number;
};

export type RetryOptions = StartOptions & {
  /** How many times the app is started before the start fails; at least 1. */
  attempts?: number;
  /** The wait before each start after the first. */
  delayMs?: number;
};

/** The app ended before it was ready; the profile it needs may still be held by the app before. */
export class AppExitedError extends Error {}

const START_TIMEOUT_MS = 120_000;
const POLL_MS = 250;
const DEFAULT_ATTEMPTS = 3;
const DEFAULT_DELAY_MS = 2_000;

async function isReady(port: number): Promise<boolean> {
  try {
    const response = await fetch(`http://127.0.0.1:${port}/status`, {
      signal: AbortSignal.timeout(2_000),
    });
    if (!response.ok) return false;
    const body = (await response.json()) as { ready?: unknown; value?: { ready?: unknown } };
    return (body.value?.ready ?? body.ready) === true;
  } catch {
    return false;
  }
}

/** Starts the app once and resolves when its WebDriver server reports it ready. */
export async function startProcess(launch: Launch, options: StartOptions = {}): Promise<Process> {
  const { timeoutMs = START_TIMEOUT_MS, pollMs = POLL_MS } = options;
  const port = await freePort();
  mkdirSync(launch.logRoot, { recursive: true });
  const logFile = path.join(launch.logRoot, `${launch.logName}.log`);
  const log = openSync(logFile, "a");
  let child: ChildProcess;
  try {
    child = spawn(launch.binary, launch.args ?? [], {
      env: { ...process.env, ...launch.env, TAURI_WEBDRIVER_PORT: String(port) },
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
    failure ??= new AppExitedError(
      `the app exited with code ${String(code)} before it was ready; its output is in ${logFile}`,
    );
  });
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (failure !== null) throw failure;
    const ready = await isReady(port);
    // The app may have exited while the answer was awaited; another process answering on the
    // port must not pass for it.
    if (failure !== null) throw failure;
    if (ready) break;
    if (Date.now() > deadline) {
      await stopProcess({ child, port, exited });
      throw new Error(`the app was not ready on port ${port} in time; its output is in ${logFile}`);
    }
    await new Promise((resolve) => setTimeout(resolve, pollMs));
  }
  return { child, port, exited };
}

/**
 * Starts the app, and starts it again when it exits before it is ready: a new app can find the
 * WebView2 profile of the one before still held. Gives up after `attempts` starts and says so.
 */
export async function startWithRetries(launch: Launch, options: RetryOptions = {}): Promise<Process> {
  const { attempts = DEFAULT_ATTEMPTS, delayMs = DEFAULT_DELAY_MS, ...start } = options;
  for (let attempt = 1; ; attempt++) {
    try {
      return await startProcess(launch, start);
    } catch (error) {
      if (!(error instanceof AppExitedError)) throw error;
      if (attempt >= attempts) {
        throw new Error(`the app did not start in ${attempts} attempts; last: ${error.message}`, {
          cause: error,
        });
      }
      console.warn(`${error.message}; starting it again (attempt ${attempt + 1} of ${attempts})`);
      await new Promise((resolve) => setTimeout(resolve, delayMs));
    }
  }
}

/** Ends the process this module started, by its PID, and waits until it is gone. */
export async function stopProcess({ child, exited }: Process): Promise<void> {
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
