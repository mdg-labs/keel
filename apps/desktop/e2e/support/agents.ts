import { type ChildProcess, execFile, execFileSync, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline";

// The `keel` command and the `keel-mcp` server, as processes of their own on the data folder of an
// app a spec started (ADR-0013). `pnpm run e2e` builds both next to the app, into `target/debug`.
// Every process made here gets KEEL_DATA_DIR, and the folder has to be one under `target/e2e`, so
// that no spec can run either binary on the real data folder; KEEL_WORKSPACE and KEEL_AGENT are
// cleared, so that both pick the only workspace of the folder and the default agent name.

const repoRoot = path.resolve(import.meta.dirname, "../../../..");
const e2eRoot = path.join(repoRoot, "target/e2e");
const binaries = path.join(repoRoot, "target/debug");
const suffix = process.platform === "win32" ? ".exe" : "";

const COMMAND_TIMEOUT_MS = 60_000;
// The server drains for up to 5 s after its standard input is closed.
const SERVER_END_TIMEOUT_MS = 30_000;

function binary(name: string): string {
  const file = path.join(binaries, `${name}${suffix}`);
  if (!existsSync(file)) {
    throw new Error(`${file} does not exist: build it with \`pnpm --dir apps/desktop run e2e\``);
  }
  return file;
}

function environment(dataDir: string): NodeJS.ProcessEnv {
  const relative = path.relative(e2eRoot, path.resolve(dataDir));
  if (dataDir === "" || relative === "" || relative.startsWith("..") || path.isAbsolute(relative)) {
    throw new Error(`refusing to run a Keel binary on ${JSON.stringify(dataDir)}, outside ${e2eRoot}`);
  }
  const env: NodeJS.ProcessEnv = { ...process.env, KEEL_DATA_DIR: path.resolve(dataDir) };
  delete env.KEEL_WORKSPACE;
  delete env.KEEL_AGENT;
  return env;
}

function endProcess(child: ChildProcess): void {
  if (child.pid === undefined || child.exitCode !== null) return;
  if (process.platform === "win32") {
    try {
      execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
    } catch {
      // It may have exited on its own between the check and the call.
    }
  } else {
    child.kill("SIGKILL");
  }
}

/** Runs `keel` with `args` on the data folder and returns what it printed on standard output. */
export function runKeel(dataDir: string, args: string[]): Promise<string> {
  return new Promise((resolve, reject) => {
    const child = execFile(
      binary("keel"),
      args,
      { env: environment(dataDir), timeout: COMMAND_TIMEOUT_MS, windowsHide: true, encoding: "utf8" },
      (error, stdout, stderr) => {
        if (error) {
          reject(new Error(`keel ${args.join(" ")} failed: ${error.message}\n${stderr}`));
        } else {
          resolve(stdout);
        }
      },
    );
    // keel reads no standard input; a closed one makes sure it never waits for any.
    child.stdin?.end();
  });
}

/** Runs `keel --json` with `args` and returns its one JSON value. */
export async function runKeelJson<T = Record<string, unknown>>(dataDir: string, args: string[]): Promise<T> {
  return JSON.parse(await runKeel(dataDir, ["--json", ...args])) as T;
}

type Answer = { id?: number; result?: unknown; error?: { message?: string } };
type Pending = { resolve: (answer: Answer) => void; reject: (error: Error) => void };

/** A running `keel-mcp` and the protocol spoken to it: one JSON-RPC message per line. */
export class McpServer {
  private readonly pending = new Map<number, Pending>();
  private readonly exited: Promise<number | null>;
  private stderr = "";
  private next = 1;
  private ended = false;
  private violation: Error | null = null;

  private constructor(private readonly child: ChildProcess) {
    this.exited = new Promise((resolve) => {
      child.once("exit", (code) => {
        this.ended = true;
        this.failPending(new Error(`keel-mcp exited with code ${String(code)}: ${this.stderr}`));
        resolve(code);
      });
      // A process that could not start has no exit to wait for.
      child.once("error", (error) => {
        this.ended = true;
        this.failPending(error);
        resolve(null);
      });
    });
    child.stderr?.setEncoding("utf8");
    child.stderr?.on("data", (chunk: string) => {
      this.stderr += chunk;
    });
    // Standard output holds protocol messages only; a line that is not one fails the spec.
    createInterface({ input: child.stdout as NodeJS.ReadableStream }).on("line", (line) => {
      try {
        const answer = JSON.parse(line) as Answer & { jsonrpc?: string };
        if (answer.jsonrpc !== "2.0") throw new Error("not a JSON-RPC message");
        const waiting = answer.id === undefined ? undefined : this.pending.get(answer.id);
        if (waiting && answer.id !== undefined) {
          this.pending.delete(answer.id);
          waiting.resolve(answer);
        }
      } catch (error) {
        this.violation = new Error(`keel-mcp wrote a line that is not a protocol message: ${line} (${String(error)})`);
        this.failPending(this.violation);
      }
    });
  }

  /** Starts the server on the data folder and completes the initialization. */
  static async start(dataDir: string): Promise<McpServer> {
    const child = spawn(binary("keel-mcp"), [], {
      env: environment(dataDir),
      stdio: ["pipe", "pipe", "pipe"],
      windowsHide: true,
    });
    const server = new McpServer(child);
    try {
      await server.request("initialize", {
        protocolVersion: "2025-06-18",
        capabilities: {},
        clientInfo: { name: "keel-e2e", version: "0" },
      });
      server.send({ jsonrpc: "2.0", method: "notifications/initialized" });
    } catch (error) {
      await server.close().catch(() => undefined);
      throw error;
    }
    return server;
  }

  private failPending(error: Error): void {
    for (const waiting of this.pending.values()) waiting.reject(error);
    this.pending.clear();
  }

  private send(message: Record<string, unknown>): void {
    if (this.ended || !this.child.stdin?.writable) throw new Error(`keel-mcp is not running: ${this.stderr}`);
    this.child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  private request(method: string, params: Record<string, unknown>): Promise<Answer> {
    if (this.violation) return Promise.reject(this.violation);
    const id = this.next++;
    return new Promise<Answer>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`keel-mcp did not answer ${method} within ${COMMAND_TIMEOUT_MS} ms: ${this.stderr}`));
      }, COMMAND_TIMEOUT_MS);
      this.pending.set(id, {
        resolve: (answer) => {
          clearTimeout(timer);
          resolve(answer);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      try {
        this.send({ jsonrpc: "2.0", id, method, params });
      } catch (error) {
        this.pending.delete(id);
        clearTimeout(timer);
        reject(error as Error);
      }
    }).then((answer) => {
      if (answer.error) throw new Error(`${method}: ${answer.error.message ?? JSON.stringify(answer.error)}`);
      return answer;
    });
  }

  /** Calls a tool that has to succeed and returns its structured content. */
  async call<T = Record<string, unknown>>(tool: string, args: Record<string, unknown>): Promise<T> {
    const { result } = await this.request("tools/call", { name: tool, arguments: args });
    const outcome = result as { isError?: boolean; structuredContent?: T };
    if (outcome.isError !== false || outcome.structuredContent === undefined) {
      throw new Error(`${tool} ${JSON.stringify(args)} was refused: ${JSON.stringify(result)}`);
    }
    return outcome.structuredContent;
  }

  /**
   * Closes the server's standard input, which ends it, and waits until it is gone. A server that
   * does not end in time is ended by its PID, and that is reported once it is gone.
   */
  async close(): Promise<void> {
    this.child.stdin?.end();
    let timer: NodeJS.Timeout | undefined;
    const timeout = new Promise<"timeout">((resolve) => {
      timer = setTimeout(() => resolve("timeout"), SERVER_END_TIMEOUT_MS);
    });
    const outcome = await Promise.race([this.exited, timeout]);
    clearTimeout(timer);
    if (outcome === "timeout") {
      endProcess(this.child);
      await this.exited;
      throw new Error(`keel-mcp did not end within ${SERVER_END_TIMEOUT_MS} ms of its standard input closing`);
    }
    if (outcome !== 0) throw new Error(`keel-mcp ended with code ${String(outcome)}: ${this.stderr}`);
    if (this.violation) throw this.violation;
  }
}
