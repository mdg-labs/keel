import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { Command_Deserialize, Query_Deserialize } from "@/lib/bindings.gen";
import {
  CoreError,
  currentWorkspace,
  execute as run,
  listWorkspaces,
  openWorkspace,
  query as ask,
  workspaceInfo,
} from "@/lib/core";
import { field, installMockCore, node, PERSON, workflow } from "./mock-core";

let core: ReturnType<typeof installMockCore>;

beforeEach(() => {
  core = installMockCore();
  core.state.items.push(node("i1", "task", "KEEL-1", "First"));
});

afterEach(() => clearMocks());

// The payloads are raw on purpose: the typed ones cannot carry a field the core does not have.
const execute = (command: unknown) => run(command as Command_Deserialize);
const query = (question: unknown) => ask(question as Query_Deserialize);

/** What a call is refused with: the plain string Tauri gives for an argument that does not deserialize. */
async function refusal(call: Promise<unknown>): Promise<unknown> {
  const error = await call.then(
    () => null,
    (rejected: unknown) => rejected,
  );
  if (!(error instanceof CoreError)) return "the call was answered";
  expect(error.kind).toBe("framework");
  return error.cause;
}

const ITEMS = {
  type: "items",
  filter: {
    type: "and",
    value: [
      { type: "predicate", value: { type: "project", projects: ["p1"] } },
      { type: "not", value: { type: "predicate", value: { type: "custom", field: "f1", op: { type: "is_empty" } } } },
    ],
  },
  sort: [{ key: { type: "rank" }, direction: "ascending" }],
  page: { limit: 10, offset: 0 },
} as const;

describe("the mock core reads a command or query like the core", () => {
  it("answers what the core accepts: omitted and null optional fields, free-form maps, every nested object", async () => {
    await execute({ type: "create_project", name: "Keel", key_prefix: "KEEL", workflow: null });
    await execute({
      type: "create_item",
      kind: "task",
      parent: "p1",
      title: "Second",
      place: { type: "after", value: "i1" },
      status: null,
      assignees: ["u1"],
      fields: { anything: { nested: [1, { x: 2 }] } },
    });
    await execute({
      type: "update_item",
      id: "i1",
      title: "Renamed",
      start_date: { type: "set", value: "2026-03-04" },
      due_date: { type: "clear" },
      priority: { type: "keep" },
    });
    await execute({ type: "update_item", id: "i1", title: undefined });
    await query({ type: "list_projects" });
    await query({ type: "list_people", include_deleted: true });
    await expect(query(ITEMS)).resolves.toMatchObject({ type: "items" });
    await expect(query({ ...ITEMS, page: undefined })).resolves.toMatchObject({ type: "items" });
    expect(core.state.items.map((item) => item.title)).toEqual(["Renamed", "Second"]);
  });

  it("refuses a command with a field its variant does not have", async () => {
    expect(await refusal(execute({ type: "update_item", id: "i1", title: "x", extra: 1 }))).toBe(
      "invalid args `command` for command: unknown field `extra`",
    );
    expect(await refusal(execute({ type: "create_project", name: "K", key_prefix: "K", id: "p1" }))).toBe(
      "invalid args `command` for command: unknown field `id`",
    );
  });

  it("refuses a query with a field its variant does not have", async () => {
    expect(await refusal(query({ type: "list_projects", extra: 1 }))).toBe(
      "invalid args `query` for command: unknown field `extra`",
    );
    expect(await refusal(query({ type: "list_people", page: { limit: 1, offset: 0 } }))).toBe(
      "invalid args `query` for command: unknown field `page`",
    );
  });

  it("refuses a stale `after` key of move_item", async () => {
    expect(await refusal(execute({ type: "move_item", id: "i1", new_parent: "p1", after: "i2" }))).toBe(
      "invalid args `command` for command: unknown field `after`",
    );
  });

  it("refuses an unknown key inside `place` and inside a patch field", async () => {
    expect(
      await refusal(
        execute({ type: "create_item", kind: "task", parent: "p1", title: "T", place: { type: "first", value: "i1" } }),
      ),
    ).toBe("invalid args `command` for command: unknown field `value` in `place`");
    expect(
      await refusal(execute({ type: "move_item", id: "i1", new_parent: "p1", place: { type: "after", sibling: "i2" } })),
    ).toBe("invalid args `command` for command: unknown field `sibling` in `place`");
    expect(
      await refusal(execute({ type: "update_item", id: "i1", due_date: { type: "set", value: "2026-03-04", on: 1 } })),
    ).toBe("invalid args `command` for command: unknown field `on` in `due_date`");
    expect(await refusal(execute({ type: "update_item", id: "i1", priority: { type: "clear", value: "high" } }))).toBe(
      "invalid args `command` for command: unknown field `value` in `priority`",
    );
  });

  it("refuses an unknown key in the page, filter and sort of an items query, at any depth", async () => {
    expect(await refusal(query({ ...ITEMS, pgae: { limit: 1, offset: 0 } }))).toBe(
      "invalid args `query` for command: unknown field `pgae`",
    );
    expect(await refusal(query({ ...ITEMS, page: { limit: 1, offset: 0, cursor: "x" } }))).toBe(
      "invalid args `query` for command: unknown field `cursor` in `page`",
    );
    expect(await refusal(query({ ...ITEMS, sort: [{ key: { type: "rank", field: "f1" }, direction: "ascending" }] }))).toBe(
      "invalid args `query` for command: unknown field `field` in `sort[0].key`",
    );
    expect(
      await refusal(
        query({
          ...ITEMS,
          filter: {
            type: "and",
            value: [{ type: "predicate", value: { type: "project", projects: ["p1"], include: true } }],
          },
        }),
      ),
    ).toBe("invalid args `query` for command: unknown field `include` in `filter.value[0].value`");
  });

  it("refuses a nested variant it does not know", async () => {
    expect(await refusal(execute({ type: "update_item", id: "i1", priority: { type: "bump" } }))).toBe(
      "invalid args `command` for command: unknown variant `bump`",
    );
  });
});

describe("the mock core installed as read-only", () => {
  it("reports every workspace as read-only the same way when it opens one and when it is asked", async () => {
    core = installMockCore({ readOnly: true });
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    expect((await workspaceInfo(false)).read_only).toBe(true);
    const opened = await openWorkspace("w2");
    expect(opened.read_only).toBe(true);
    expect((await workspaceInfo(false)).read_only).toBe(true);
  });

  it("reports a workspace that is read-only itself as read-only when it opens it, and a writable one as writable", async () => {
    core = installMockCore();
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: true,
      problem: null,
    });
    expect((await openWorkspace("w2")).read_only).toBe(true);
    expect((await openWorkspace("w1")).read_only).toBe(false);
  });
});

describe("the mock core after a failed start", () => {
  it("lists the workspaces and has none open, until one is opened, which becomes the open one", async () => {
    core = installMockCore();
    core.state.startupError = { kind: "startup", message: "the workspace is damaged" };
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    expect((await listWorkspaces()).map((workspace) => workspace.id)).toEqual(["w1", "w2"]);
    await expect(currentWorkspace()).rejects.toMatchObject({ message: "the workspace is damaged" });
    await expect(workspaceInfo(true)).rejects.toMatchObject({ message: "the workspace is damaged" });

    expect((await openWorkspace("w2")).workspace.id).toBe("w2");
    expect((await currentWorkspace()).id).toBe("w2");
    expect((await workspaceInfo(false)).workspace.id).toBe("w2");
  });
});

describe("the mock core judges the workspace a call names, as the shell does", () => {
  /** A call as the shell receives it, without the typed client that would add the workspace. */
  const invoke = (command: string, args: Record<string, unknown>): Promise<unknown> =>
    (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__.invoke(command, args);
  const rename = { type: "rename_workspace", name: "Renamed" };
  const list = { type: "list_projects" };
  const refused = (workspace: string) => ({
    kind: "workspace_changed",
    message: `the workspace ${workspace} is no longer the open one`,
  });

  it("refuses a command and a query for a workspace that is not the open one, and runs nothing", async () => {
    await expect(invoke("core_execute", { workspace: "w2", command: rename })).rejects.toEqual(
      refused("w2"),
    );
    await expect(invoke("core_query", { workspace: "w2", query: list })).rejects.toEqual(
      refused("w2"),
    );
    expect(core.state.workspaces[0]?.name).toBe("My workspace");
  });

  it("runs a call for the open workspace and one that names none", async () => {
    await invoke("core_execute", { workspace: "w1", command: rename });
    expect(core.state.workspaces[0]?.name).toBe("Renamed");
    await invoke("core_execute", { workspace: null, command: { ...rename, name: "Again" } });
    expect(core.state.workspaces[0]?.name).toBe("Again");
    await invoke("core_query", { query: list });
  });

  it("judges the call when the shell runs it: a call that waited across a switch is refused", async () => {
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    let release = () => {};
    core.state.queued.set(
      "core_execute:rename_workspace",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const held = invoke("core_execute", { workspace: "w1", command: rename });
    await openWorkspace("w2");
    release();
    await expect(held).rejects.toEqual(refused("w1"));
    expect(core.state.workspaces.map((workspace) => workspace.name)).toEqual([
      "My workspace",
      "Second",
    ]);
  });

  it("does not refuse a call that was run for the open workspace when the switch comes before its answer", async () => {
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    let release = () => {};
    core.state.gates.set(
      "core_execute:rename_workspace",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const held = invoke("core_execute", { workspace: "w1", command: rename });
    await openWorkspace("w2");
    release();
    await expect(held).resolves.toBeTruthy();
    // The call acts on the workspace it was judged against; the switch did not move it.
    expect(core.state.workspaces.map((workspace) => workspace.name)).toEqual([
      "Renamed",
      "Second",
    ]);
  });

  it("records the workspace of a call apart from what it asked", async () => {
    await invoke("core_execute", { workspace: "w1", command: rename });
    expect(core.callsOf("core_execute:rename_workspace")).toEqual([
      { command: "core_execute", payload: { command: rename }, workspace: "w1" },
    ]);
  });
});

describe("the exports of the mock core", () => {
  const invoke = (command: string, args: Record<string, unknown>): Promise<unknown> =>
    (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__.invoke(command, args);

  it("refuse a file in the open workspace's folder, however it is spelled, and no other", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    for (const path of [
      "C:\\data\\workspaces\\w1\\workspace.json",
      "c:/data/workspaces/W1/doc/all.csv",
    ]) {
      const refused = {
        kind: "validation",
        message: `invalid: an export cannot be written into the workspace folder: ${path}`,
      };
      await expect(invoke("export_json", { workspace: "w1", path, project: null })).rejects.toEqual(
        refused,
      );
      await expect(invoke("export_csv", { workspace: "w1", path, project: "p1" })).rejects.toEqual(
        refused,
      );
    }
    for (const path of ["C:\\data\\workspaces\\beside.json", "C:\\data\\workspaces\\w10\\a.json"]) {
      const args = { workspace: "w1", path, project: null };
      await expect(invoke("export_json", args)).resolves.toBeNull();
    }
  });

  it("refuses a CSV export without a project, as the shell's command does", async () => {
    const args = { workspace: "w1", path: "D:\\all.csv", project: null };
    await expect(invoke("export_csv", args)).rejects.toMatch(
      /^invalid args `project` for command `export_csv`/,
    );
  });
});

describe("the items query of the mock core", () => {
  const inProject = (project: string) => ({
    type: "items",
    filter: {
      type: "and",
      value: [{ type: "predicate", value: { type: "project", projects: [project] } }],
    },
    page: { limit: 10, offset: 0 },
  });

  it("answers the items of the project asked for, with that project in the rows and in the total", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"), node("p2", "project", "WEB", "Website"));
    const other = node("i2", "task", "WEB-1", "Second");
    other.status = core.state.items[0].status;
    core.state.items.push(other);
    core.state.itemProjects.set("i2", "p2");

    const second = await query(inProject("p2"));
    expect(second).toMatchObject({
      type: "items",
      value: { total: 1, rows: [{ node: { id: "i2" }, project: "p2" }] },
    });
    const first = await query(inProject("p1"));
    expect(first).toMatchObject({
      type: "items",
      value: { total: 1, rows: [{ node: { id: "i1" }, project: "p1" }] },
    });
  });
});

describe("the search query of the mock core", () => {
  const search = (extra: Record<string, unknown> = {}) => ({
    type: "search",
    text: "fix",
    filter: { type: "and", value: [] },
    page: { limit: 10, offset: 0 },
    ...extra,
  });
  const idsOf = (answer: unknown) =>
    (answer as { value: { rows: { node: { id: string } }[] } }).value.rows.map((row) => row.node.id);

  it("leaves a deleted item out of the rows and of the total, unless deleted ones are asked for", async () => {
    core.state.items.push(node("i2", "task", "KEEL-2", "Fix board"), node("i3", "task", "KEEL-3", "Fix list"));
    core.state.items[1].tombstone = { deleted_at: 1, deleted_by: "u0" };

    const live = await query(search());
    expect(idsOf(live)).toEqual(["i3"]);
    expect(live).toMatchObject({ value: { total: 1 } });

    const all = await query(search({ include_deleted: true }));
    expect(idsOf(all)).toEqual(["i2", "i3"]);
    expect(all).toMatchObject({ value: { total: 2 } });

    const onlyDeleted = await query(
      search({
        include_deleted: true,
        filter: { type: "and", value: [{ type: "predicate", value: { type: "deleted", deleted: true } }] },
      }),
    );
    expect(idsOf(onlyDeleted)).toEqual(["i2"]);
  });
});

describe("the item_by_key query of the mock core", () => {
  const byKey = async (key: string, extra: Record<string, unknown> = {}) =>
    (await query({ type: "item_by_key", key, ...extra })) as { type: string; value: { node: { id: string } } | null };
  const idOf = async (key: string, extra: Record<string, unknown> = {}) => (await byKey(key, extra)).value?.node.id ?? null;
  const gone = { deleted_at: 1, deleted_by: "u0" };
  const created = (item: ReturnType<typeof node>, at: number) => {
    item.audit = { ...item.audit, created_at: at };
    return item;
  };

  beforeEach(() => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  });

  it("answers the item whose current key it is, in any case, with the detail get_item gives", async () => {
    core.state.items.push(node("i2", "task", "KEEL-2", "Second"));
    const found = await byKey("keel-2");
    expect(found).toMatchObject({ type: "item", value: { node: { id: "i2" }, parent: "p1", project: "p1" } });
    expect(found.value).toEqual(
      ((await query({ type: "get_item", id: "i2", include_deleted: false })) as { value: unknown }).value,
    );
  });

  it("answers an item by an earlier key, and the item whose current key it is before one that holds it as an alias", async () => {
    const renumbered = created(node("i2", "task", "KEEL-9", "Renumbered"), 1);
    renumbered.key_aliases = ["KEEL-1", "OLD-4"];
    core.state.items.push(renumbered);
    core.state.items[0] = created(core.state.items[0], 5);
    expect(await idOf("OLD-4")).toBe("i2");
    expect(await idOf("old-4")).toBe("i2");
    // i2 is the earlier by creation, yet the item whose current key it is comes first.
    expect(await idOf("KEEL-1")).toBe("i1");

    core.state.items[0].tombstone = { deleted_at: 1, deleted_by: "u0" };
    expect(await idOf("KEEL-1")).toBe("i2");
  });

  it("gives a key that two items hold to the earlier by creation time, then by ID", async () => {
    const later = created(node("i3", "task", "KEEL-3", "Later"), 7);
    const earlier = created(node("i4", "task", "KEEL-4", "Earlier"), 6);
    const sameTime = created(node("i0", "task", "KEEL-5", "Same time"), 7);
    for (const item of [later, earlier, sameTime]) item.key_aliases = ["OLD-1"];
    core.state.items.push(later, earlier, sameTime);
    expect(await idOf("OLD-1")).toBe("i4");

    earlier.tombstone = gone;
    expect(await idOf("OLD-1")).toBe("i0");
    expect(await idOf("OLD-1", { include_deleted: true })).toBe("i4");
  });

  it("leaves a deleted item out unless deleted ones are asked for, and then falls back to a live alias holder", async () => {
    core.state.items[0].tombstone = gone;
    expect(await byKey("KEEL-1")).toEqual({ type: "item", value: null });
    expect(await idOf("KEEL-1", { include_deleted: false })).toBeNull();
    expect(await idOf("KEEL-1", { include_deleted: true })).toBe("i1");

    const holder = created(node("i2", "task", "KEEL-8", "Holder"), 9);
    holder.key_aliases = ["KEEL-1"];
    core.state.items.push(holder);
    expect(await idOf("KEEL-1")).toBe("i2");
    expect(await idOf("KEEL-1", { include_deleted: true })).toBe("i1");
  });

  it("leaves out an item below a deleted project, and keeps a live subtask below a deleted task", async () => {
    core.state.projects.push(node("p2", "project", "WEB", "Website"));
    core.state.items.push(node("i2", "task", "WEB-1", "Below"), node("i3", "subtask", "WEB-2", "Subtask"));
    core.state.itemProjects.set("i2", "p2");
    core.state.itemProjects.set("i3", "p2");
    core.state.parents.set("i3", "i2");
    core.state.projects[1].tombstone = gone;
    expect(await idOf("WEB-1")).toBeNull();
    expect(await idOf("WEB-2")).toBeNull();
    expect(await idOf("WEB-1", { include_deleted: true })).toBe("i2");

    core.state.projects[1].tombstone = null;
    core.state.items[1].tombstone = gone;
    expect(await idOf("WEB-1")).toBeNull();
    expect(await idOf("WEB-2")).toBe("i3");
  });

  it("answers no item for an unknown key and for a text that is not an item key", async () => {
    expect(await byKey("KEEL-99")).toEqual({ type: "item", value: null });
    for (const text of ["", "KEEL", "KEEL-", "KEEL-0", "KEEL-01", "KEEL--1", "KEEL-+1", " KEEL-1", "KEEL-1 ", "K-1", "KEELKEEL1-1", "KEEL-4294967296", "KE-EL-1"]) {
      expect(await idOf(text), text).toBeNull();
    }
    expect(await idOf("KEEL-1")).toBe("i1");
  });

  it("refuses a field the core's query does not have", async () => {
    expect(await refusal(query({ type: "item_by_key", key: "KEEL-1", extra: 1 }))).toBe(
      "invalid args `query` for command: unknown field `extra`",
    );
  });
});

describe("where the search of the mock core says it matched", () => {
  const rowsOf = async (text: string) =>
    (
      (await query({ type: "search", text, filter: { type: "and", value: [] }, page: { limit: 10, offset: 0 } })) as {
        value: { rows: { node: { id: string }; search: unknown }[] };
      }
    ).value.rows;

  it("gives the title ranges and the description's excerpt, in UTF-16 code units, and none for a field that did not match", async () => {
    core.state.items.length = 0;
    core.state.items.push(node("i2", "task", "KEEL-2", "😀 Budget plan"), node("i3", "task", "KEEL-3", "Other"));
    core.state.descriptions.set("i3", "😀 the budget line");

    const rows = await rowsOf("budget");
    expect(rows.map((row) => row.node.id)).toEqual(["i2", "i3"]);
    expect(rows[0]?.search).toEqual({ title: [{ start: 3, end: 9 }], excerpt: null });
    expect(rows[1]?.search).toEqual({
      title: [],
      excerpt: { text: "😀 the budget line", ranges: [{ start: 7, end: 13 }], cut_before: false, cut_after: false },
    });
  });
});

describe("the unreadable fields get_item answers", () => {
  it("names the fields whose stored value the mock does not read for the field's type, in ID order", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    core.state.fields.push(field("f-b", "Estimate", "number"), field("f-a", "Notes", "text"), field("f-c", "Flag", "checkbox"));
    const task = node("t1", "task", "KEEL-1", "Task");
    task.field_values = {
      "f-a": { type: "number", value: 4 },
      "f-b": { type: "text", value: "about ten" },
      "f-c": { type: "checkbox", value: true },
      "f-gone": { type: "text", value: "no definition" },
    };
    core.state.items.push(task);

    const answer = (await query({ type: "get_item", id: "t1" })) as { value: { unreadable_fields: string[] } };
    expect(answer.value.unreadable_fields).toEqual(["f-a", "f-b"]);
  });
});

describe("the hierarchy of the mock core", () => {
  const children = async (parent: string) =>
    (
      (await query({ type: "list_children", parent })) as { value: { rows: { node: { id: string } }[] } }
    ).value.rows.map((row) => row.node.id);
  const read = async (id: string) =>
    (await query({ type: "get_item", id })) as { value: { parent: string; project: string } };

  function seedTwoProjects() {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"), node("p2", "project", "WEB", "Website"));
    core.state.items.push(node("t2", "task", "WEB-1", "Task of the second"), node("t3", "task", "WEB-2", "Another task"));
    for (const id of ["t2", "t3"]) {
      core.state.parents.set(id, "p2");
      core.state.itemProjects.set(id, "p2");
    }
  }

  it("finds an item that was created under a task of the second project there, with its parent and project", async () => {
    seedTwoProjects();
    await execute({ type: "create_item", kind: "subtask", parent: "t2", title: "Child", place: { type: "last" } });
    const created = core.state.items.at(-1)?.id as string;

    expect(await children("t2")).toEqual([created]);
    expect((await read(created)).value).toMatchObject({ parent: "t2", project: "p2" });
    await execute({ type: "create_item", kind: "task", parent: "p2", title: "Top", place: { type: "last" } });
    const top = core.state.items.at(-1)?.id as string;
    expect((await read(top)).value).toMatchObject({ parent: "p2", project: "p2" });
  });

  it("keeps the parent and the project of a fixture that sets none, as the project", async () => {
    seedTwoProjects();
    expect((await read("i1")).value).toMatchObject({ parent: "p1", project: "p1" });
  });

  it("moves an item under another node, so that the children and the item follow, and answers the move back", async () => {
    seedTwoProjects();
    await execute({ type: "create_item", kind: "subtask", parent: "t2", title: "Child", place: { type: "last" } });
    const child = core.state.items.at(-1)?.id as string;

    const moved = await execute({ type: "move_item", id: child, new_parent: "t3", place: { type: "first" } });
    expect(await children("t2")).toEqual([]);
    expect(await children("t3")).toEqual([child]);
    expect((await read(child)).value).toMatchObject({ parent: "t3", project: "p2" });
    expect(moved.inverse).toEqual({
      type: "move_item",
      id: child,
      new_parent: "t2",
      place: { type: "first" },
    });

    await execute(moved.inverse as Command_Deserialize);
    expect(await children("t2")).toEqual([child]);
    expect(await children("t3")).toEqual([]);
  });

  it("refuses a move into the item's own subtree, into another project, and after a node that is not a child", async () => {
    seedTwoProjects();
    await execute({ type: "create_item", kind: "subtask", parent: "t2", title: "Child", place: { type: "last" } });
    const child = core.state.items.at(-1)?.id as string;
    const refused = (command: unknown) =>
      execute(command).then(
        () => "accepted",
        (error: unknown) => (error as CoreError).message,
      );

    expect(await refused({ type: "move_item", id: "t2", new_parent: child, place: { type: "first" } })).toBe(
      `invalid: moving t2 under ${child} would put it inside its own subtree`,
    );
    expect(await refused({ type: "move_item", id: child, new_parent: "p1", place: { type: "first" } })).toBe(
      `invalid: ${child} is not in the same project as p1`,
    );
    expect(
      await refused({ type: "move_item", id: child, new_parent: "t3", place: { type: "after", value: "t2" } }),
    ).toBe("invalid: t2 is not a child of t3");
    expect(await children("t2")).toEqual([child]);
  });
});

describe("the inverse of a restore in the mock core", () => {
  const deletedBy = (id: string) => core.state.items.find((item) => item.id === id)?.tombstone;

  it("deletes the item and the children its restore brought back again, with the item as their cause", async () => {
    core.state.items.push(node("i2", "subtask", "KEEL-2", "Child"));
    core.state.parents.set("i2", "i1");
    await execute({ type: "delete_item", id: "i1" });
    expect(deletedBy("i2")).toMatchObject({ cascaded_from: "i1" });

    const restored = await execute({ type: "restore_item", id: "i1" });
    expect(deletedBy("i1")).toBeNull();
    expect(deletedBy("i2")).toBeNull();
    expect(restored.inverse).toEqual({ type: "delete_item", id: "i1" });

    await execute(restored.inverse as Command_Deserialize);
    expect(deletedBy("i1")).toBeTruthy();
    expect(deletedBy("i2")).toMatchObject({ cascaded_from: "i1" });
  });

  it("restores what was live below the item before, in the same batch, and undoes to that state", async () => {
    core.state.items.push(node("i2", "subtask", "KEEL-2", "Live child"));
    core.state.parents.set("i2", "i1");
    core.state.items[0].tombstone = { deleted_at: 1, deleted_by: "u0" };

    const restored = await execute({ type: "restore_item", id: "i1" });
    expect(restored.inverse).toEqual({
      type: "batch",
      commands: [
        { type: "delete_item", id: "i1" },
        { type: "restore_item", id: "i2" },
      ],
    });

    await execute(restored.inverse as Command_Deserialize);
    expect(deletedBy("i1")).toBeTruthy();
    expect(deletedBy("i2")).toBeNull();
  });
});

describe("the reorder of the mock core", () => {
  const reorder = (id: string, between: (string | null)[]) => execute({ type: "reorder_item", id, between });
  const order = () => core.state.items.map((item) => item.id);

  function seedTwoProjects() {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"), node("p2", "project", "WEB", "Website"));
    core.state.items.push(node("i2", "task", "KEEL-2", "Second"), node("w1", "task", "WEB-1", "Of the website"));
    core.state.itemProjects.set("w1", "p2");
  }

  it("refuses a neighbour of another project before it moves anything", async () => {
    seedTwoProjects();
    for (const between of [["w1", null], [null, "w1"], ["i2", "w1"]]) {
      const error = await reorder("i1", between).then(
        () => null,
        (rejected: unknown) => rejected as CoreError,
      );
      expect(error?.message).toBe("invalid: w1 is not another item of the same project");
    }
    expect(order()).toEqual(["i1", "i2", "w1"]);
  });

  it("accepts a neighbour of the same project", async () => {
    seedTwoProjects();
    await reorder("i1", ["i2", null]);
    expect(order()).toEqual(["i2", "i1", "w1"]);
  });

  describe("with ranks", () => {
    const rankOf = (id: string) => core.state.items.find((item) => item.id === id)?.rank;
    const ranked = (...ranks: [string, string][]) => {
      core.state.items.splice(0);
      for (const [id, rank] of ranks) {
        core.state.items.push({ ...node(id, "task", `KEEL-${id}`, `Card ${id}`), rank });
      }
    };
    const listed = async () =>
      (
        (await query({
          type: "items",
          sort: [{ key: { type: "rank" }, direction: "ascending" }],
          filter: { type: "and", value: [] },
          page: { limit: 10, offset: 0 },
        })) as { value: { rows: { node: { id: string } }[] } }
      ).value.rows.map((row) => row.node.id);

    it("puts an item for (x, null) one rank past x, whatever ranks after x", async () => {
      core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
      ranked(["1", "81"], ["2", "82"], ["3", "83"], ["4", "84"]);
      await reorder("1", ["2", null]);
      // As in the core, the new rank is the one the next item has.
      expect(rankOf("1")).toBe("83");
      expect(rankOf("3")).toBe("83");
    });

    it("leaves an item that is after x already where it is for (x, null)", async () => {
      core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
      ranked(["1", "81"], ["2", "82"], ["3", "83"], ["4", "84"]);
      await reorder("4", ["2", null]);
      expect(rankOf("4")).toBe("84");
      expect(await listed()).toEqual(["1", "2", "3", "4"]);
    });

    it("puts an item between two neighbours halfway between their ranks", async () => {
      core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
      ranked(["1", "81"], ["2", "82"], ["3", "83"], ["4", "84"]);
      await reorder("4", ["2", "3"]);
      expect(rankOf("4")).toBe("82.5");
      expect(await listed()).toEqual(["1", "2", "4", "3"]);
    });

    it("restores the ranks and the order of the batch it is in when the batch is refused", async () => {
      core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
      ranked(["1", "81"], ["2", "82"], ["3", "83"]);
      await expect(
        execute({
          type: "batch",
          commands: [
            { type: "reorder_item", id: "3", between: ["1", "2"] },
            { type: "reorder_item", id: "1", between: ["gone", null] },
          ],
        }),
      ).rejects.toMatchObject({ message: "invalid: gone is not another item of the same project" });
      expect(rankOf("3")).toBe("83");
      expect(await listed()).toEqual(["1", "2", "3"]);
    });
  });

  describe("sorted by the time of deletion", () => {
    const listed = async (direction: "ascending" | "descending") =>
      (
        (await query({
          type: "items",
          sort: [{ key: { type: "deleted_at" }, direction }],
          filter: { type: "and", value: [] },
          include_deleted: true,
          page: { limit: 10, offset: 0 },
        })) as { value: { rows: { node: { id: string } }[] } }
      ).value.rows.map((row) => row.node.id);

    it("orders by the tombstone, not by the last change, and puts an item that is not deleted last either way", async () => {
      core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
      core.state.items.splice(0);
      const deleted = (id: string, changed: number, at: number) => {
        const item = node(id, "task", `KEEL-${id}`, `Card ${id}`);
        item.audit = { ...item.audit, updated_at: changed };
        item.tombstone = { deleted_at: at, deleted_by: PERSON };
        return item;
      };
      core.state.items.push(
        node("live", "task", "KEEL-0", "Live"),
        deleted("a", 3, 10),
        deleted("b", 2, 30),
        deleted("c", 1, 20),
      );
      expect(await listed("descending")).toEqual(["b", "c", "a", "live"]);
      expect(await listed("ascending")).toEqual(["a", "c", "b", "live"]);
    });
  });
});

describe("the stamp of an edit in the mock core", () => {
  const stamped = (id: string) => core.state.items.find((item) => item.id === id)?.audit.updated_at as number;
  const refused = (command: unknown) =>
    execute(command).then(
      () => "accepted",
      (error: unknown) => (error as CoreError).message,
    );

  beforeEach(() => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    core.state.items.push(node("i2", "task", "KEEL-2", "Second"));
  });

  it("raises updated_at of an item whose stored value a command changes", async () => {
    const edits = [
      { type: "update_item", id: "i1", title: "Renamed" },
      { type: "update_item", id: "i1", due_date: { type: "set", value: "2026-03-04" } },
      { type: "update_item", id: "i1", priority: { type: "set", value: "high" } },
      { type: "set_assignees", id: "i1", persons: ["u1"] },
      { type: "set_status", id: "i1", status: "s2" },
    ];
    let before = stamped("i1");
    for (const edit of edits) {
      await execute(edit);
      expect(stamped("i1"), JSON.stringify(edit)).toBeGreaterThan(before);
      before = stamped("i1");
    }
    expect(stamped("i2")).toBe(0);
  });

  it("raises updated_at of the items a batch edits", async () => {
    await execute({
      type: "batch",
      commands: [
        { type: "set_status", id: "i1", status: "s2" },
        { type: "set_status", id: "i2", status: "s2" },
      ],
    });
    expect(stamped("i1")).toBeGreaterThan(0);
    expect(stamped("i2")).toBeGreaterThan(0);
  });

  it("leaves updated_at alone when a command sets what the item holds already", async () => {
    await execute({ type: "update_item", id: "i1", title: "Renamed" });
    const held = stamped("i1");
    await execute({ type: "update_item", id: "i1", title: "Renamed", priority: { type: "keep" } });
    await execute({ type: "set_assignees", id: "i1", persons: [] });
    await execute({ type: "set_status", id: "i2", status: "s2" });
    await execute({ type: "set_status", id: "i2", status: "s2" });
    const set = stamped("i2");
    await execute({ type: "set_status", id: "i2", status: "s2" });
    expect(stamped("i1")).toBe(held);
    expect(stamped("i2")).toBe(set);
  });

  it("leaves updated_at alone for a move, a reorder, a deletion and a restore", async () => {
    await execute({ type: "move_item", id: "i1", new_parent: "p1", place: { type: "last" } });
    await execute({ type: "reorder_item", id: "i1", between: ["i2", null] });
    await execute({ type: "delete_item", id: "i1" });
    await execute({ type: "restore_item", id: "i1" });
    expect(stamped("i1")).toBe(0);
  });

  it("changes nothing when a batch is refused", async () => {
    expect(
      await refused({
        type: "batch",
        commands: [
          { type: "set_status", id: "i1", status: "s2" },
          { type: "reorder_item", id: "i2", between: ["gone", null] },
        ],
      }),
    ).toBe("invalid: gone is not another item of the same project");
    expect(stamped("i1")).toBe(0);
    expect(core.state.items[0].status).toBeNull();
  });
});

describe("the parent in the rows of the mock core", () => {
  const rowsOf = (answer: unknown) =>
    (answer as { value: { rows: { node: { id: string }; shown_parent: string }[] } }).value.rows;
  const parentOfRows = (answer: unknown) => Object.fromEntries(rowsOf(answer).map((row) => [row.node.id, row.shown_parent]));
  const everything = { type: "items", filter: { type: "and", value: [] }, page: { limit: 10, offset: 0 } };

  it("names the parent get_item answers, in the items rows and in the search rows", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    core.state.items.push(node("t2", "task", "KEEL-2", "Child task"));
    await execute({ type: "create_item", kind: "subtask", parent: "t2", title: "Child task step", place: { type: "last" } });
    const created = core.state.items.at(-1)?.id as string;
    await execute({ type: "create_item", kind: "task", parent: "p1", title: "Top", place: { type: "last" } });
    const top = core.state.items.at(-1)?.id as string;

    const parent = async (id: string) =>
      ((await query({ type: "get_item", id })) as { value: { parent: string } }).value.parent;
    const items = parentOfRows(await query(everything));
    const found = parentOfRows(
      await query({ type: "search", text: "child", filter: { type: "and", value: [] }, page: { limit: 10, offset: 0 } }),
    );

    expect(await parent(created)).toBe("t2");
    expect(items).toMatchObject({ i1: "p1", t2: "p1", [created]: "t2", [top]: "p1" });
    expect(found).toMatchObject({ t2: "p1", [created]: "t2" });
  });
});

describe("the workflow lookup of set_status in the mock core", () => {
  it("reads the workflow of the project the item is in, as the other commands read the project", async () => {
    const statuses = ["a", "b"].map((id) => ({ id, name: id, category: "todo" as const, color: "gray" }));
    const strict = { ...workflow("w1", statuses), transitions: [] };
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"), node("p2", "project", "WEB", "Website"));
    core.state.projects[0].workflow = "w1";
    core.state.projects[1].workflow = "w2";
    core.state.workflows.push(strict, workflow("w2", statuses));
    core.state.items[0].status = "a";

    // In the first project no move is allowed.
    await expect(execute({ type: "set_status", id: "i1", status: "b" })).rejects.toThrow(
      "the workflow does not allow moving from a to b",
    );
    core.state.itemProjects.set("i1", "p2");
    await expect(execute({ type: "set_status", id: "i1", status: "b" })).resolves.toBeDefined();
  });
});

describe("the activity query of the mock core", () => {
  const entry = (counter: number, ts: number, peer = "1") => ({
    change: { peer, counter, lamport: counter },
    command_id: `c${counter}`,
    ts,
    author: "u1",
    author_kind: "human" as const,
    client: "app" as const,
    attribution: "commit" as const,
    command: "update_item",
    entity: { type: "node" as const, id: "i1" },
    changes: [],
  });
  const activity = async (question: Record<string, unknown> = {}) =>
    (await query({ type: "activity", ...question })) as {
      type: string;
      value: { entries: { change: { counter: number } }[]; total: number };
    };
  const counters = async (question: Record<string, unknown> = {}) =>
    (await activity(question)).value.entries.map((found) => found.change.counter);

  it("answers every entry, newest first, with the order the core gives to entries of one time", async () => {
    core.state.activity.push(entry(1, 100), entry(2, 300), entry(3, 200), entry(4, 300, "2"), entry(5, 300));
    // The same `ts`: the latest Lamport time first, then the higher peer (as text), then the higher counter.
    core.state.activity[3].change.lamport = 9;
    core.state.activity[4].change.lamport = 9;
    expect((await activity()).type).toBe("history");
    expect(await counters()).toEqual([4, 5, 2, 3, 1]);
    expect((await activity()).value.total).toBe(5);
  });

  it("keeps the entries at or after `since`, and counts only those", async () => {
    core.state.activity.push(entry(1, 100), entry(2, 200), entry(3, 300));
    expect(await counters({ since: 200 })).toEqual([3, 2]);
    expect((await activity({ since: 200 })).value.total).toBe(2);
    expect(await counters({ since: null })).toEqual([3, 2, 1]);
  });

  it("answers the page asked for with the total of the whole query, and refuses a page size the core refuses", async () => {
    core.state.activity.push(entry(1, 100), entry(2, 200), entry(3, 300));
    const second = await activity({ page: { limit: 2, offset: 2 } });
    expect(second.value.entries.map((found) => found.change.counter)).toEqual([1]);
    expect(second.value.total).toBe(3);
    await expect(query({ type: "activity", page: { limit: 0, offset: 0 } })).rejects.toThrow(
      "the page size must be from 1 to 1000",
    );
    await expect(query({ type: "activity", page: { limit: 1_001, offset: 0 } })).rejects.toThrow(
      "the page size must be from 1 to 1000",
    );
  });

  it("refuses a field the core's query does not have", async () => {
    expect(await refusal(query({ type: "activity", entity: { type: "unplaced" } }))).toContain(
      "unknown field `entity`",
    );
  });
});

describe("the saved views of the mock core", () => {
  const views = async (scope?: string | null, includeDeleted = false) =>
    (await query({ type: "list_views", scope, include_deleted: includeDeleted })) as {
      type: "views";
      value: { views: { id: string; name: string; rank: string }[] };
    };

  const create = (name: string, scope: unknown = { type: "workspace" }) =>
    execute({
      type: "create_view",
      name,
      kind: "list",
      scope,
      filter: { type: "and", value: [] },
      sort: [{ key: { type: "custom", field: "f1" }, direction: "ascending" }],
      group_by: { type: "custom", field: "f1" },
      columns: [{ type: "custom", field: "f1" }, { type: "title" }],
    });

  it("creates views at the end of their scope, and lists the views of one scope by rank", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await create("First");
    await create("Second");
    await create("Of the project", { type: "project", project: "p1" });
    expect((await views()).value.views.map((view) => view.name)).toEqual(["First", "Second"]);
    expect((await views("p1")).value.views.map((view) => view.name)).toEqual(["Of the project"]);
    await expect(query({ type: "get_view", id: "v1" })).resolves.toMatchObject({
      type: "view",
      value: { name: "First", columns: [{ type: "custom", field: "f1" }, { type: "title" }] },
    });
    await expect(query({ type: "get_view", id: "nope" })).resolves.toEqual({ type: "view", value: null });
  });

  it("refuses a blank name, an unknown project and a deleted one, as the core does", async () => {
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    core.state.projects[0].tombstone = { deleted_at: 0, deleted_by: "u1" };
    await expect(create("  ")).rejects.toThrow("the name is empty");
    await expect(create("A", { type: "project", project: "p9" })).rejects.toThrow("p9");
    await expect(create("A", { type: "project", project: "p1" })).rejects.toThrow("is deleted");
  });

  it("refuses a sort by the time of deletion on a new view and on an update, as the core does", async () => {
    const message =
      "invalid: a saved view cannot sort by the time of deletion, because it never lists deleted items";
    const byDeletion = [
      { key: { type: "title" }, direction: "ascending" },
      { key: { type: "deleted_at" }, direction: "descending" },
    ];
    await expect(
      execute({ type: "create_view", name: "Trash", kind: "list", scope: { type: "workspace" }, sort: byDeletion }),
    ).rejects.toMatchObject({ message });
    expect(core.state.views).toEqual([]);

    await create("First");
    const before = structuredClone(core.state.views);
    await expect(
      execute({
        type: "update_view",
        id: "v1",
        filter: { type: "keep" },
        sort: { type: "set", value: byDeletion },
        group_by: { type: "keep" },
        columns: { type: "keep" },
      }),
    ).rejects.toMatchObject({ message });
    expect(core.state.views).toEqual(before);

    // Another key of the time is stored.
    await execute({
      type: "update_view",
      id: "v1",
      filter: { type: "keep" },
      sort: { type: "set", value: [{ key: { type: "updated_at" }, direction: "descending" }] },
      group_by: { type: "keep" },
      columns: { type: "keep" },
    });
    expect(core.state.views[0]?.sort).toEqual([{ key: { type: "updated_at" }, direction: "descending" }]);
  });

  it("renames, updates and reorders a live view, with the inverse the core gives", async () => {
    await create("First");
    await create("Second");
    expect(await execute({ type: "rename_view", id: "v1", name: "One" })).toMatchObject({
      inverse: { type: "rename_view", id: "v1", name: "First" },
    });
    expect(await execute({ type: "rename_view", id: "v1", name: "One" })).toMatchObject({ change: null });

    const updated = await execute({
      type: "update_view",
      id: "v1",
      filter: { type: "keep" },
      sort: { type: "clear" },
      group_by: { type: "clear" },
      columns: { type: "keep" },
    });
    expect(updated.inverse).toMatchObject({
      sort: { type: "set", value: [{ key: { type: "custom", field: "f1" }, direction: "ascending" }] },
      group_by: { type: "set", value: { type: "custom", field: "f1" } },
      filter: { type: "keep" },
      columns: { type: "keep" },
    });
    expect(core.state.views[0]).toMatchObject({ sort: [], group_by: null });

    await execute({ type: "reorder_view", id: "v1", between: ["v2", null] });
    expect((await views()).value.views.map((view) => view.name)).toEqual(["Second", "One"]);
    await expect(execute({ type: "reorder_view", id: "v1", between: ["v1", null] })).rejects.toThrow(
      "not another view",
    );
  });

  it("deletes and restores a view, and refuses what the core refuses", async () => {
    await create("First");
    expect(await execute({ type: "delete_view", id: "v1" })).toMatchObject({
      inverse: { type: "restore_view", id: "v1" },
    });
    expect((await views()).value.views).toEqual([]);
    expect((await views(null, true)).value.views.map((view) => view.id)).toEqual(["v1"]);
    await expect(execute({ type: "delete_view", id: "v1" })).rejects.toThrow("already deleted");
    await expect(execute({ type: "rename_view", id: "v1", name: "x" })).rejects.toThrow("is deleted");
    await execute({ type: "restore_view", id: "v1" });
    await expect(execute({ type: "restore_view", id: "v1" })).rejects.toThrow("is not deleted");
    await expect(execute({ type: "delete_view", id: "v9" })).rejects.toThrow("v9");
  });

  it("refuses a field the core's view commands do not have", async () => {
    expect(
      await refusal(execute({ type: "create_view", name: "A", kind: "list", scope: { type: "workspace" }, color: "red" })),
    ).toContain("unknown field `color`");
    expect(
      await refusal(execute({ type: "update_view", id: "v1", name: { type: "keep" } })),
    ).toContain("unknown field `name`");
  });
});
