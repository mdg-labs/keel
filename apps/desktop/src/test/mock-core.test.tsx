import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { Command_Deserialize, Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError, execute as run, openWorkspace, query as ask, workspaceInfo } from "@/lib/core";
import { installMockCore, node } from "./mock-core";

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
