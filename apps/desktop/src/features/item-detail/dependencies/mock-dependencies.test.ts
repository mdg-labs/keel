// The dependency handlers of the mock core are what the tests of the section and (later) the Gantt
// chart read the core through, so they are held to the core's rules here
// (`crates/keel-core/src/commands/dependency.rs`, `Query::ListDependencies`).
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { Command_Deserialize, DependencyRow, Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError, execute as run, query as ask } from "@/lib/core";
import { node } from "@/test/mock-core";
import { dependency, type Shell, seed } from "./test-seed";

let shell: Shell;

beforeEach(() => {
  shell = seed();
});

afterEach(() => clearMocks());

const execute = (command: unknown) => run(command as Command_Deserialize);
const query = (question: unknown) => ask(question as Query_Deserialize);

async function rows(project = "p1", include_deleted = false): Promise<DependencyRow[]> {
  const answer = await query({ type: "list_dependencies", project, include_deleted });
  if (answer.type !== "dependencies") throw new Error("not a dependency list");
  return answer.value.dependencies;
}

async function refusal(command: unknown): Promise<string> {
  const failure = await execute(command).then(
    () => null,
    (rejected: unknown) => rejected,
  );
  if (!(failure instanceof CoreError)) return "the command was accepted";
  return failure.message;
}

describe("ListDependencies in the mock core", () => {
  it("lists the live dependencies of the project with both ends, oldest first", async () => {
    const found = await rows();
    expect(found.map((row) => [row.dependency.from, row.dependency.to])).toEqual([
      ["t2", "t1"],
      ["t1", "t3"],
    ]);
    expect(found[0]?.predecessor?.key).toBe("KEEL-2");
    expect(found[0]?.successor?.key).toBe("KEEL-1");
    expect(await rows("p2")).toEqual([]);
  });

  it("reads the state from the dates: kept after the due day, violated on it or before it, unscheduled without a date", async () => {
    const { items } = shell.state;
    const set = (id: string, start: string | null, due: string | null) => {
      const item = items.find((candidate) => candidate.id === id);
      if (item) Object.assign(item, { start_date: start, due_date: due });
    };
    expect((await rows()).map((row) => row.state)).toEqual(["kept", "violated"]);
    // t3 starts on the day t1 is due: on it is violated.
    set("t3", "2026-06-20", "2026-06-25");
    expect((await rows())[1]?.state).toBe("violated");
    set("t3", "2026-06-21", "2026-06-25");
    expect((await rows())[1]?.state).toBe("kept");
    set("t3", null, null);
    expect((await rows())[1]?.state).toBe("unscheduled");
    set("t3", "2026-06-21", null);
    set("t1", "2026-06-10", null);
    expect((await rows())[1]?.state).toBe("unscheduled");
  });

  it("leaves out a deleted dependency and one with a deleted end, unless deleted ones are asked for", async () => {
    const [first] = shell.state.dependencies;
    if (first) first.tombstone = { deleted_at: 1, deleted_by: "u" };
    const t3 = shell.state.items.find((item) => item.id === "t3");
    if (t3) t3.tombstone = { deleted_at: 1, deleted_by: "u" };
    expect(await rows()).toEqual([]);
    expect((await rows("p1", true)).map((row) => row.dependency.id)).toEqual(["d1", "d2"]);
  });

  it("lists the earlier of two live rows of one pair, and a deleted row does not hide a live one", async () => {
    shell.state.dependencies.push(dependency("d3", "t2", "t1"));
    expect((await rows("p1", true)).map((row) => row.dependency.id)).toEqual(["d1", "d2"]);
    const [first] = shell.state.dependencies;
    if (first) first.tombstone = { deleted_at: 1, deleted_by: "u" };
    expect((await rows()).map((row) => row.dependency.id)).toEqual(["d2", "d3"]);
  });
});

describe("AddDependency in the mock core", () => {
  it("writes a new row, answers the removal as its inverse and reports the dependency as changed", async () => {
    const done = await execute({ type: "add_dependency", from: "t4", to: "t1" });
    expect(done.inverse).toEqual({ type: "remove_dependency", from: "t4", to: "t1" });
    expect(done.changed).toHaveLength(1);
    expect(done.changed[0]?.type).toBe("dependency");
    expect((await rows()).map((row) => [row.dependency.from, row.dependency.to])).toContainEqual(["t4", "t1"]);
  });

  it.each([
    ["an item on itself", { from: "t1", to: "t1" }, "invalid: an item cannot depend on itself"],
    ["a project", { from: "p1", to: "t1" }, "invalid: p1 is a project; only an epic, a task or a subtask can be an end of a dependency"],
    ["an item of another project", { from: "x1", to: "t1" }, "invalid: the ends are in different projects (p2 and p1)"],
    ["a pair that is there", { from: "t2", to: "t1" }, "invalid: t2 already has a dependency to t1"],
    ["a cycle", { from: "t3", to: "t1" }, "invalid: a dependency from t3 to t1 would close a cycle: t1 already leads to t3"],
    ["a longer cycle", { from: "t3", to: "t2" }, "invalid: a dependency from t3 to t2 would close a cycle: t2 already leads to t3"],
    ["an item that does not exist", { from: "nope", to: "t1" }, "item nope does not exist"],
  ])("refuses %s", async (_name, pair, message) => {
    const before = shell.state.dependencies.length;
    expect(await refusal({ type: "add_dependency", ...pair })).toBe(message);
    expect(shell.state.dependencies).toHaveLength(before);
  });

  it("refuses a deleted end", async () => {
    const t4 = shell.state.items.find((item) => item.id === "t4");
    if (t4) t4.tombstone = { deleted_at: 1, deleted_by: "u" };
    expect(await refusal({ type: "add_dependency", from: "t4", to: "t1" })).toBe("invalid: item t4 is deleted");
  });

  it("counts a path through a deleted item for no cycle", async () => {
    const t6 = node("t6", "task", "KEEL-6", "Sixth");
    shell.state.items.push(t6);
    shell.state.dependencies.push(dependency("d4", "t1", "t6"), dependency("d5", "t6", "t5"));
    expect(await refusal({ type: "add_dependency", from: "t5", to: "t1" })).toContain("would close a cycle");
    t6.tombstone = { deleted_at: 1, deleted_by: "u" };
    expect(await refusal({ type: "add_dependency", from: "t5", to: "t1" })).toBe("the command was accepted");
  });
});

describe("RemoveDependency in the mock core", () => {
  it("deletes the live rows of the pair and answers the addition as its inverse", async () => {
    shell.state.dependencies.push(dependency("d3", "t2", "t1"));
    const done = await execute({ type: "remove_dependency", from: "t2", to: "t1" });
    expect(done.inverse).toEqual({ type: "add_dependency", from: "t2", to: "t1" });
    expect(done.changed.map((entity) => (entity as { id: string }).id)).toEqual(["d1", "d3"]);
    expect((await rows()).map((row) => row.dependency.id)).toEqual(["d2"]);
  });

  it("changes nothing, and has no inverse, for a pair without a live row", async () => {
    const done = await execute({ type: "remove_dependency", from: "t4", to: "t5" });
    expect(done.changed).toEqual([]);
    expect(done.change).toBeNull();
    expect(done.inverse).toBeNull();
    expect(shell.state.dependencies).toHaveLength(2);
  });

  it("has no inverse when adding the pair would be refused in the state the removal leaves", async () => {
    const t2 = shell.state.items.find((item) => item.id === "t2");
    if (t2) t2.tombstone = { deleted_at: 1, deleted_by: "u" };
    const done = await execute({ type: "remove_dependency", from: "t2", to: "t1" });
    expect(done.changed).toHaveLength(1);
    expect(done.inverse).toBeNull();
  });

  it("is refused for fields its variant does not have, as the core reads a command", async () => {
    const failure = await execute({ type: "remove_dependency", from: "t2", to: "t1", id: "d1" }).then(
      () => null,
      (rejected: unknown) => rejected,
    );
    expect(failure).toBeInstanceOf(CoreError);
    expect((failure as CoreError).kind).toBe("framework");
  });
});
