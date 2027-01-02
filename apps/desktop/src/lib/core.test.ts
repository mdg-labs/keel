import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toastManager } from "@/components/ui/toast";
import {
  ask,
  CoreError,
  execute,
  onCommandExecuted,
  onOutcomeUnknown,
  onWorkspaceClosed,
  onWorkspaceSwitched,
  openWorkspace,
  query,
  replay,
  resetWorkspaceReadOnly,
  settle,
  workspaceInfo,
  workspaceSwitchUnderWay,
} from "./core";

beforeEach(() => resetWorkspaceReadOnly());

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

/** Resolves to the `CoreError` a call rejects with. */
async function failure(call: Promise<unknown>): Promise<CoreError> {
  const error = await call.then(
    () => null,
    (rejected: unknown) => rejected,
  );
  expect(error).toBeInstanceOf(CoreError);
  return error as CoreError;
}

describe("settle", () => {
  it("gives the data of a result", async () => {
    expect(await settle(Promise.resolve({ status: "ok", data: 3 } as const))).toBe(3);
  });

  it("raises the typed error of the core as a keel error, and tells a read-only workspace", async () => {
    const refused = await failure(
      settle(
        Promise.resolve({
          status: "error",
          error: { kind: "validation", message: "invalid: the title is empty" },
        } as const),
      ),
    );
    expect(refused.kind).toBe("keel");
    expect(refused.message).toBe("invalid: the title is empty");
    expect(refused.error).toEqual({ kind: "validation", message: "invalid: the title is empty" });
    expect(refused.readOnly).toBe(false);

    const readOnly = await failure(
      settle(
        Promise.resolve({
          status: "error",
          error: { kind: "read_only", doc_version: 9, supported: 2, message: "newer" },
        } as const),
      ),
    );
    expect(readOnly.kind).toBe("keel");
    expect(readOnly.readOnly).toBe(true);
  });

  it("raises an error that is not an object with a kind as a framework failure", async () => {
    for (const error of ["command nope not found", { message: "no kind" }, { kind: 3 }, null]) {
      const raised = await failure(
        settle(Promise.resolve({ status: "error", error } as { status: "error"; error: unknown })),
      );
      expect(raised.kind).toBe("framework");
      expect(raised.error).toBeNull();
      expect(raised.readOnly).toBe(false);
      expect(raised.message).toMatch(/^The app could not run the command: /);
    }
  });

  it("raises a rejected promise as a framework failure", async () => {
    const raised = await failure(settle(Promise.reject(new Error("gone"))));
    expect(raised.kind).toBe("framework");
    expect(raised.message).toBe("The command did not finish: Error: gone");
  });
});

describe("execute and query", () => {
  const command = { type: "rename_workspace", name: "Home" } as const;
  const question = { type: "list_projects" } as const;

  it("send the command and the query to the shell and give what it answers", async () => {
    const calls: unknown[] = [];
    mockIPC((name, payload) => {
      calls.push({ name, payload });
      if (name === "core_execute") return { command_id: "c1", version: "01" };
      return { type: "projects", value: [] };
    });
    expect(await execute(command)).toEqual({ command_id: "c1", version: "01" });
    expect(await query(question)).toEqual({ type: "projects", value: [] });
    expect(calls).toEqual([
      { name: "core_execute", payload: { workspace: null, command } },
      { name: "core_query", payload: { workspace: null, query: question } },
    ]);
  });

  it("raise the typed error of the core as a keel error", async () => {
    const refusal = { kind: "conflict", message: "the command no longer fits" };
    mockIPC(() => {
      throw refusal;
    });
    for (const call of [execute(command), query(question)]) {
      const raised = await failure(call);
      expect(raised.kind).toBe("keel");
      expect(raised.error).toEqual(refusal);
    }
  });

  it("raise the string Tauri rejects an unknown command or argument with as a framework failure", async () => {
    mockIPC(() => {
      throw "command core_execute not found";
    });
    for (const call of [execute(command), query(question)]) {
      const raised = await failure(call);
      expect(raised.kind).toBe("framework");
      expect(raised.message).toBe(
        "The app could not run the command: command core_execute not found",
      );
    }
  });

  it("raise a rejection with an Error as a framework failure", async () => {
    mockIPC(() => {
      throw new Error("the webview lost the shell");
    });
    for (const call of [execute(command), query(question)]) {
      const raised = await failure(call);
      expect(raised.kind).toBe("framework");
      expect(raised.message).toBe("The command did not finish: Error: the webview lost the shell");
    }
  });
});

describe("announcing commands", () => {
  const command = { type: "rename_workspace", name: "Home" } as const;
  const answer = { command_id: "c1", version: "01", inverse: null };

  it("tells a listener about each command execute ran and what the core answered", async () => {
    mockIPC(() => answer);
    const seen: unknown[] = [];
    const stop = onCommandExecuted((executed, ran) => seen.push({ executed, ran }));
    await execute(command);
    expect(seen).toEqual([{ executed: answer, ran: command }]);
    stop();
    await execute(command);
    expect(seen).toHaveLength(1);
  });

  it("does not announce a command that failed, or one that replay ran", async () => {
    const seen: unknown[] = [];
    const stop = onCommandExecuted((executed) => seen.push(executed));
    mockIPC(() => {
      throw { kind: "conflict", message: "the command no longer fits" };
    });
    await failure(execute(command));
    mockIPC(() => answer);
    expect(await replay(command)).toEqual(answer);
    expect(seen).toEqual([]);
    stop();
  });

  it("does not announce a command that was answered after the app switched workspaces", async () => {
    let answerNow: () => void = () => {};
    mockIPC((name) => {
      if (name === "workspace_open") return { workspace: { id: "w2", name: "Second" } };
      return new Promise((resolve) => {
        answerNow = () => resolve(answer);
      });
    });
    const seen: unknown[] = [];
    const stop = onCommandExecuted((executed) => seen.push(executed));
    const running = execute(command);
    await openWorkspace("w2");
    answerNow();
    await running;
    expect(seen).toEqual([]);
    stop();
  });

  it("tells a listener when the app has switched workspaces", async () => {
    mockIPC(() => ({ workspace: { id: "w2", name: "Second" } }));
    const switched = vi.fn();
    const stop = onWorkspaceSwitched(switched);
    await openWorkspace("w2");
    expect(switched).toHaveBeenCalledTimes(1);
    stop();
    await openWorkspace("w2");
    expect(switched).toHaveBeenCalledTimes(1);
  });
});

describe("a write that failed after its record reached the log", () => {
  const command = { type: "rename_workspace", name: "Home" } as const;
  const answer = { command_id: "c1", version: "01", inverse: null };
  const recovered = { kind: "recovered", message: "cannot flush", executed: answer };
  const unknown = { kind: "outcome_unknown", message: "it is not known" };

  /** A shell whose `core_execute` fails with `error`, held until `release` runs. */
  function held(error: unknown) {
    let release: () => void = () => {};
    mockIPC(async (name) => {
      if (name === "workspace_open") return { workspace: { id: "w2", name: "Second" } };
      await new Promise<void>((resolve) => {
        release = resolve;
      });
      throw error;
    });
    return () => release();
  }

  function heard() {
    const executed: unknown[] = [];
    const lost: CoreError[] = [];
    const stops = [
      onCommandExecuted((done) => executed.push(done)),
      onOutcomeUnknown((error) => lost.push(error)),
    ];
    return { executed, lost, stop: () => stops.forEach((stop) => stop()) };
  }

  it("is run and replayed with what was executed when the command was made", async () => {
    const toast = vi.spyOn(toastManager, "add").mockReturnValue("t");
    mockIPC(() => {
      throw recovered;
    });
    const seen = heard();
    expect(await execute(command)).toEqual(answer);
    expect(await replay(command)).toEqual(answer);
    expect(seen.executed).toEqual([answer]);
    expect(seen.lost).toEqual([]);
    expect(toast.mock.calls.map(([shown]) => [shown.title, shown.description])).toEqual([
      ["The change was made, but saving it failed", "cannot flush"],
      ["The change was made, but saving it failed", "cannot flush"],
    ]);
    seen.stop();
  });

  it("tells what listens when the outcome is not known, and toasts for execute only", async () => {
    const toast = vi.spyOn(toastManager, "add").mockReturnValue("t");
    mockIPC(() => {
      throw unknown;
    });
    const seen = heard();
    expect((await failure(execute(command))).outcomeUnknown).toBe(true);
    expect(toast).toHaveBeenCalledTimes(1);
    expect(toast).toHaveBeenLastCalledWith(
      expect.objectContaining({ title: "It is not known whether the change was made" }),
    );
    expect((await failure(replay(command))).outcomeUnknown).toBe(true);
    expect(toast).toHaveBeenCalledTimes(1);
    expect(seen.lost.map((error) => error.message)).toEqual(["it is not known", "it is not known"]);
    seen.stop();
  });

  it.each([
    ["was made", recovered],
    ["may have been made", unknown],
  ])("says nothing of one that %s in a workspace that was left meanwhile", async (_name, error) => {
    const toast = vi.spyOn(toastManager, "add").mockReturnValue("t");
    const release = held(error);
    const seen = heard();
    const running = execute(command).catch(() => undefined);
    await openWorkspace("w2");
    release();
    await running;
    expect(toast).not.toHaveBeenCalled();
    expect(seen.executed).toEqual([]);
    expect(seen.lost).toEqual([]);
    seen.stop();
  });
});

describe("workspaceSwitchUnderWay", () => {
  it("is true from the call of openWorkspace until the shell has answered, whether it worked or not", async () => {
    let answer: () => void = () => {};
    let refuse = false;
    mockIPC(
      () =>
        new Promise((resolve, reject) => {
          answer = () =>
            refuse
              ? reject({ kind: "storage", message: "the workspace is damaged" })
              : resolve({ workspace: { id: "w2", name: "Second" } });
        }),
    );
    expect(workspaceSwitchUnderWay()).toBe(false);

    const worked = openWorkspace("w2");
    expect(workspaceSwitchUnderWay()).toBe(true);
    answer();
    await worked;
    expect(workspaceSwitchUnderWay()).toBe(false);

    refuse = true;
    const failed = failure(openWorkspace("w2"));
    expect(workspaceSwitchUnderWay()).toBe(true);
    answer();
    expect((await failed).message).toBe("the workspace is damaged");
    expect(workspaceSwitchUnderWay()).toBe(false);
  });

  it("stays true until the last of two switches has settled", async () => {
    const answers: (() => void)[] = [];
    mockIPC(
      () =>
        new Promise((resolve) => {
          answers.push(() => resolve({ workspace: { id: "w2", name: "Second" } }));
        }),
    );
    const first = openWorkspace("w2");
    const second = openWorkspace("w2");
    answers[0]();
    await first;
    expect(workspaceSwitchUnderWay()).toBe(true);
    answers[1]();
    await second;
    expect(workspaceSwitchUnderWay()).toBe(false);
  });
});

describe("ask", () => {
  it("gives the value of the kind of answer asked for", async () => {
    mockIPC(() => ({ type: "projects", value: [] }));
    expect(await ask({ type: "list_projects" }, "projects")).toEqual([]);
  });

  it("raises an answer of another kind as a framework failure, never an empty value", async () => {
    mockIPC(() => ({ type: "items", value: { rows: [], total: 0 } }));
    const raised = await failure(ask({ type: "list_projects" }, "projects"));
    expect(raised.kind).toBe("framework");
    expect(raised.message).toBe("The core answered list_projects with items, not projects");
  });
});

describe("workspaceInfo", () => {
  it("passes retry to the shell and raises its typed error", async () => {
    const asked: unknown[] = [];
    mockIPC((_name, payload) => {
      asked.push(payload);
      throw { kind: "startup", message: "held by another process" };
    });
    const raised = await failure(workspaceInfo(true));
    expect(raised.kind).toBe("keel");
    expect(raised.error).toEqual({ kind: "startup", message: "held by another process" });
    expect(asked).toEqual([{ retry: true }]);
  });
});

describe("a read-only workspace", () => {
  const command = { type: "rename_workspace", name: "Home" } as const;
  const answer = { command_id: "c1", version: "01", inverse: null };
  const info = (readOnly: boolean) => ({ workspace: { id: "w", name: "W" }, read_only: readOnly });
  const message = "This workspace was written by a newer version of Keel and can only be read.";

  /**
   * A shell whose `workspace_info` and `workspace_open` answer what `open` says, whose
   * `core_execute` answers `answer`, and that counts the `core_execute` calls it gets.
   */
  function shell() {
    const state = {
      sent: 0,
      readOnly: false,
      openFails: false,
      holds: new Map<string, Promise<void>>(),
    };
    mockIPC(async (name) => {
      if (name === "core_execute") {
        state.sent += 1;
        return answer;
      }
      // The answer is what the shell would give when it is asked, whatever happens while it waits.
      const asked = info(state.readOnly);
      await state.holds.get(name);
      if (name === "workspace_open" && state.openFails) {
        throw { kind: "storage", message: "the workspace is damaged" };
      }
      return asked;
    });
    return state;
  }

  /** Holds the answers of the call `name` until the returned function runs. */
  function holdAnswers(state: ReturnType<typeof shell>, name: string) {
    let release = () => {};
    state.holds.set(
      name,
      new Promise<void>((resolve) => {
        release = () => {
          state.holds.delete(name);
          resolve();
        };
      }),
    );
    return release;
  }

  it("refuses execute and replay without sending once workspaceInfo has said it is read-only", async () => {
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    for (const send of [execute, replay]) {
      const refused = await failure(send(command));
      expect(refused.readOnly).toBe(true);
      expect(refused.kind).toBe("read_only");
      expect(refused.message).toBe(message);
    }
    expect(state.sent).toBe(0);
  });

  it("names the older Keel that holds the workspace when it refuses, until an answer names none", async () => {
    let answered: object = { ...info(true), older_writer: "mcp" };
    mockIPC(async () => answered);
    const older =
      "An older version of Keel (the keel-mcp server) had it open when Keel opened it. Close that one and restart Keel to make changes here.";
    await workspaceInfo(false);
    expect((await failure(execute(command))).message).toBe(older);
    expect((await failure(replay(command))).message).toBe(older);
    answered = info(true);
    await openWorkspace("w2");
    expect((await failure(execute(command))).message).toBe(message);
    answered = { ...info(true), older_writer: "mcp" };
    await openWorkspace("w3");
    expect((await failure(execute(command))).message).toBe(older);
    answered = info(true);
    await workspaceInfo(false);
    expect((await failure(execute(command))).message).toBe(message);
  });

  it("refuses once openWorkspace has opened a read-only workspace, and sends again after a writable one", async () => {
    const state = shell();
    state.readOnly = true;
    await openWorkspace("w2");
    expect((await failure(execute(command))).readOnly).toBe(true);
    expect((await failure(replay(command))).readOnly).toBe(true);
    expect(state.sent).toBe(0);

    state.readOnly = false;
    await openWorkspace("w1");
    expect(await execute(command)).toEqual(answer);
    expect(await replay(command)).toEqual(answer);
    expect(state.sent).toBe(2);
  });

  it("sends again once workspaceInfo answers writable after a read-only answer", async () => {
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    state.readOnly = false;
    await workspaceInfo(true);
    expect(await execute(command)).toEqual(answer);
    expect(state.sent).toBe(1);
  });

  it("judges a command sent during a switch from a writable workspace by the workspace that is open, and refuses after the answer", async () => {
    const state = shell();
    state.readOnly = false;
    await workspaceInfo(false);
    state.readOnly = true;
    const release = holdAnswers(state, "workspace_open");
    const switching = openWorkspace("w2");
    expect(workspaceSwitchUnderWay()).toBe(true);
    expect(await execute(command)).toEqual(answer);
    expect(state.sent).toBe(1);
    release();
    await switching;
    expect((await failure(execute(command))).readOnly).toBe(true);
    expect(state.sent).toBe(1);
  });

  it("refuses a command sent during a switch from a read-only workspace, and sends after the answer", async () => {
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    state.readOnly = false;
    const release = holdAnswers(state, "workspace_open");
    const switching = openWorkspace("w2");
    expect((await failure(execute(command))).readOnly).toBe(true);
    expect(state.sent).toBe(0);
    release();
    await switching;
    expect(await execute(command)).toEqual(answer);
    expect(state.sent).toBe(1);
  });

  it("keeps the old workspace's state when the switch fails", async () => {
    const state = shell();
    state.openFails = true;
    state.readOnly = false;
    await workspaceInfo(false);
    state.readOnly = true;
    await failure(openWorkspace("w2"));
    expect(await execute(command)).toEqual(answer);
    expect(state.sent).toBe(1);

    state.readOnly = true;
    state.openFails = false;
    await openWorkspace("w3");
    state.readOnly = false;
    state.openFails = true;
    await failure(openWorkspace("w4"));
    expect((await failure(execute(command))).readOnly).toBe(true);
    expect(state.sent).toBe(1);
  });

  it("does not take the answer of a workspaceInfo that was asked before a switch for the new workspace's", async () => {
    const state = shell();
    state.readOnly = false;
    const release = holdAnswers(state, "workspace_info");
    const asked = workspaceInfo(false);
    state.readOnly = true;
    await openWorkspace("w2");
    release();
    await asked;
    expect((await failure(execute(command))).readOnly).toBe(true);
    expect(state.sent).toBe(0);
  });

  it("shows one toast with the message for a refusal, early or answered by the core", async () => {
    const add = vi.spyOn(toastManager, "add");
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    await failure(execute(command));
    expect(add).toHaveBeenCalledTimes(1);
    expect(add).toHaveBeenLastCalledWith({
      id: "workspace-read-only",
      type: "error",
      title: "This workspace is read-only",
      description: message,
    });

    // A flag that is stale: the core is asked and refuses.
    resetWorkspaceReadOnly();
    const core = "the document has schema version 9; this Keel supports up to 2 and opens it read-only";
    mockIPC(() => {
      throw { kind: "read_only", doc_version: 9, supported: 2, message: core };
    });
    const refused = await failure(execute(command));
    expect(refused.kind).toBe("keel");
    expect(refused.readOnly).toBe(true);
    expect(add).toHaveBeenCalledTimes(2);
    expect(add).toHaveBeenLastCalledWith({
      id: "workspace-read-only",
      type: "error",
      title: "This workspace is read-only",
      description: core,
    });
  });

  it("shows no toast for another failure or for a replay", async () => {
    const add = vi.spyOn(toastManager, "add");
    mockIPC(() => {
      throw { kind: "conflict", message: "the command no longer fits" };
    });
    await failure(execute(command));
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    await failure(replay(command));
    expect(add).not.toHaveBeenCalled();
  });

  it("does not announce a command it refused", async () => {
    const state = shell();
    state.readOnly = true;
    await workspaceInfo(false);
    const seen: unknown[] = [];
    const stop = onCommandExecuted((executed) => seen.push(executed));
    await failure(execute(command));
    stop();
    expect(seen).toEqual([]);
  });
});

describe("the workspace a request names", () => {
  const command = { type: "rename_workspace", name: "Home" } as const;
  const question = { type: "list_projects" } as const;
  const answer = { command_id: "c1", version: "01", inverse: null };
  const info = (id: string) => ({ workspace: { id, name: id }, read_only: false });
  const projects = { type: "projects", value: [] };

  /**
   * A shell with one workspace open, as `workspace_open` changes it. A `core_execute` or
   * `core_query` is judged when it is answered, as the shell does when its task runs: one that
   * names another workspace than the open one is refused as `workspace_changed`. `holds` delays
   * the answer of a call by name, after the call has been read.
   */
  function shell(open: string) {
    const state = {
      open,
      sent: [] as { name: string; workspace: unknown }[],
      holds: new Map<string, Promise<void>>(),
    };
    mockIPC(async (name, payload) => {
      const { workspace } = payload as { workspace?: string | null };
      if (name === "core_execute" || name === "core_query") state.sent.push({ name, workspace });
      // The shell has the new workspace open as soon as it has the call; only the answer waits.
      if (name === "workspace_open") state.open = (payload as { id: string }).id;
      await state.holds.get(name);
      if (name === "workspace_info" || name === "workspace_open") return info(state.open);
      if (workspace != null && workspace !== state.open) {
        throw { kind: "workspace_changed", message: `${workspace} is no longer open` };
      }
      return name === "core_execute" ? answer : projects;
    });
    return state;
  }

  function hold(state: ReturnType<typeof shell>, name: string) {
    let release = () => {};
    state.holds.set(
      name,
      new Promise<void>((resolve) => {
        release = () => {
          state.holds.delete(name);
          resolve();
        };
      }),
    );
    return release;
  }

  it("is none until the app has been told which workspace is open, and then the one it was told", async () => {
    const state = shell("w1");
    await execute(command);
    await workspaceInfo(false);
    await execute(command);
    await query(question);
    await replay(command);
    await openWorkspace("w2");
    await execute(command);
    await query(question);
    expect(state.sent).toEqual([
      { name: "core_execute", workspace: null },
      { name: "core_execute", workspace: "w1" },
      { name: "core_query", workspace: "w1" },
      { name: "core_execute", workspace: "w1" },
      { name: "core_execute", workspace: "w2" },
      { name: "core_query", workspace: "w2" },
    ]);
  });

  it("is the workspace that was left for a request sent while the switch is under way", async () => {
    const state = shell("w1");
    await workspaceInfo(false);
    const release = hold(state, "workspace_open");
    const switching = openWorkspace("w2");
    // The shell has the new workspace open, but its answer has not reached the app.
    await vi.waitFor(() => expect(state.open).toBe("w2"));
    const refused = await failure(execute(command));
    expect(refused.workspaceLeft).toBe(true);
    expect(state.sent.at(-1)).toEqual({ name: "core_execute", workspace: "w1" });
    release();
    await switching;
  });

  it("raises a command that was sent for a workspace that was left as such, and announces and reports nothing", async () => {
    const state = shell("w1");
    await workspaceInfo(false);
    const release = hold(state, "core_execute");
    const seen: unknown[] = [];
    const closed = vi.fn();
    const stopSeen = onCommandExecuted((executed) => seen.push(executed));
    const stopClosed = onWorkspaceClosed(closed);
    const running = failure(execute(command));
    await vi.waitFor(() => expect(state.sent).toHaveLength(1));
    await openWorkspace("w2");
    release();
    const refused = await running;
    stopSeen();
    stopClosed();
    expect(refused.kind).toBe("keel");
    expect(refused.workspaceLeft).toBe(true);
    expect(refused.readOnly).toBe(false);
    expect(refused.workspaceClosed).toBe(false);
    expect(seen).toEqual([]);
    expect(closed).not.toHaveBeenCalled();
  });

  it("is asked again for the open workspace when a query was sent for one that was left", async () => {
    const state = shell("w1");
    await workspaceInfo(false);
    const release = hold(state, "core_query");
    const asking = query(question);
    await vi.waitFor(() => expect(state.sent).toHaveLength(1));
    const switching = openWorkspace("w2");
    await vi.waitFor(() => expect(state.open).toBe("w2"));
    release();
    await switching;
    expect(await asking).toEqual(projects);
    expect(state.sent).toEqual([
      { name: "core_query", workspace: "w1" },
      { name: "core_query", workspace: "w2" },
    ]);
  });

  it("raises a refused query once when it is refused again", async () => {
    mockIPC((name) => {
      if (name === "workspace_info") return info("w1");
      throw { kind: "workspace_changed", message: "w1 is no longer open" };
    });
    await workspaceInfo(false);
    const refused = await failure(query(question));
    expect(refused.workspaceLeft).toBe(true);
  });
});
