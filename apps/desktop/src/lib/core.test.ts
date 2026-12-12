import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { ask, CoreError, execute, query, settle, workspaceInfo } from "./core";

afterEach(() => clearMocks());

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
      { name: "core_execute", payload: { command } },
      { name: "core_query", payload: { query: question } },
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
