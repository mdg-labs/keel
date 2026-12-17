import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { type Launch, type Process, startProcess, startWithRetries, stopProcess } from "./process";

// A stand-in for the app, a node script. Like the embedded WebDriver server it answers `/status`
// from the moment it listens, with `ready: false` until FAKE_READY_AFTER_MS has passed (never when
// it is -1). Like an app that finds its WebView2 profile held, it is not ready and exits with code
// 101 shortly after, while FAKE_LOCK names a file that exists; it deletes that file as it exits
// unless FAKE_KEEP_LOCK is set, as the profile is free once the old app's processes are gone.
const FAKE_APP = `
const http = require("node:http");
const fs = require("node:fs");
const started = Date.now();
const readyAfter = Number(process.env.FAKE_READY_AFTER_MS);
const lock = process.env.FAKE_LOCK;
http
  .createServer((_req, res) => {
    const held = lock && fs.existsSync(lock);
    const ready = !held && readyAfter >= 0 && Date.now() - started >= readyAfter;
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({ value: { ready, message: "" } }));
  })
  .listen(Number(process.env.TAURI_WEBDRIVER_PORT), "127.0.0.1");
setTimeout(() => {
  if (lock && fs.existsSync(lock)) {
    console.error("failed to create webview: 0x800700AA");
    if (!process.env.FAKE_KEEP_LOCK) fs.rmSync(lock);
    process.exit(101);
  }
}, 300);
`;

let scratch: string;
let started: Process[];

beforeEach(() => {
  scratch = mkdtempSync(path.join(tmpdir(), "keel-e2e-process-"));
  started = [];
});

afterEach(async () => {
  for (const app of started) await stopProcess(app);
  rmSync(scratch, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
});

function launch(logName: string, env: Record<string, string>): Launch {
  return {
    binary: process.execPath,
    args: ["-e", FAKE_APP],
    env,
    logRoot: path.join(scratch, "logs"),
    logName,
  };
}

function logOf(name: string): string {
  return readFileSync(path.join(scratch, "logs", `${name}.log`), "utf8");
}

async function status(port: number): Promise<{ value: { ready: boolean } }> {
  const response = await fetch(`http://127.0.0.1:${port}/status`);
  return (await response.json()) as { value: { ready: boolean } };
}

function heldProfile(): string {
  const lock = path.join(scratch, "profile.lock");
  writeFileSync(lock, "");
  return lock;
}

describe("startProcess", () => {
  it("returns only once the server reports the app ready", async () => {
    const app = await startProcess(launch("ready", { FAKE_READY_AFTER_MS: "700" }), { pollMs: 50 });
    started.push(app);
    expect((await status(app.port)).value.ready).toBe(true);
  });

  it("fails with the exit code and the log when the app exits after its server answered", async () => {
    const failing = launch("exits", {
      FAKE_READY_AFTER_MS: "-1",
      FAKE_LOCK: heldProfile(),
      FAKE_KEEP_LOCK: "1",
    });
    const error = await startProcess(failing, { pollMs: 50 }).then(
      () => new Error("the start succeeded"),
      (reason: unknown) => reason as Error,
    );
    expect(error.message).toContain("code 101");
    expect(error.message).toContain(path.join(scratch, "logs", "exits.log"));
  });
});

describe("startWithRetries", () => {
  it("starts again when the profile of the app before is still held", async () => {
    const lock = heldProfile();
    const app = await startWithRetries(launch("held", { FAKE_READY_AFTER_MS: "0", FAKE_LOCK: lock }), {
      pollMs: 50,
      delayMs: 50,
    });
    started.push(app);
    expect(existsSync(lock)).toBe(false);
    expect((await status(app.port)).value.ready).toBe(true);
    expect(logOf("held").match(/0x800700AA/g)).toHaveLength(1);
  });

  it("gives up after a bounded number of starts and says so", async () => {
    const failing = launch("gives-up", {
      FAKE_READY_AFTER_MS: "0",
      FAKE_LOCK: heldProfile(),
      FAKE_KEEP_LOCK: "1",
    });
    await expect(startWithRetries(failing, { attempts: 2, pollMs: 50, delayMs: 50 })).rejects.toThrow(
      /did not start in 2 attempts.*code 101/,
    );
    expect(logOf("gives-up").match(/0x800700AA/g)).toHaveLength(2);
  });
});
