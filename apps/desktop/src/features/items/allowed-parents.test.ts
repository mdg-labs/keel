import { describe, expect, it } from "vitest";
import { node } from "@/test/mock-core";
import { childKind, movableParents } from "./allowed-parents";

const project = node("p1", "project", "KEEL", "Keel");
const epic = node("e1", "epic", "KEEL-1", "Epic");
const otherEpic = node("e2", "epic", "KEEL-2", "Other epic");
const task = node("t1", "task", "KEEL-3", "Task");
const otherTask = node("t2", "task", "KEEL-4", "Other task");
const subtask = node("s1", "subtask", "KEEL-5", "Subtask");

const rows = [epic, otherEpic, task, otherTask, subtask].map((candidate) => ({
  node: candidate,
  shown_parent: null as string | null,
}));
const ids = (nodes: { id: string }[]) => nodes.map((candidate) => candidate.id);

describe("childKind", () => {
  it("is the kind under an epic or a task, and none under a subtask", () => {
    expect(childKind("epic")).toBe("task");
    expect(childKind("task")).toBe("subtask");
    expect(childKind("subtask")).toBeNull();
  });
});

describe("movableParents", () => {
  it("offers only the project to an epic, without the epics", () => {
    expect(ids(movableParents(epic, project, rows))).toEqual(["p1"]);
  });

  it("offers the project and the other epics to a task, and not the tasks or subtasks", () => {
    expect(ids(movableParents(task, project, rows))).toEqual(["p1", "e1", "e2"]);
  });

  it("offers only the tasks to a subtask, without the item itself", () => {
    expect(ids(movableParents(subtask, project, rows))).toEqual(["t1", "t2"]);
  });

  it("leaves out the item itself, whatever kind its row says", () => {
    const itself = { node: { ...epic, id: "t1" }, shown_parent: "p1" };
    expect(ids(movableParents(task, project, [itself, ...rows]))).toEqual(["p1", "e1", "e2"]);
  });

  it("leaves out whatever is in the item's own subtree, at any depth", () => {
    const deep = [
      { node: epic, shown_parent: "p1" },
      { node: otherEpic, shown_parent: "t1" },
      { node: node("e3", "epic", "KEEL-6", "Deeper epic"), shown_parent: "e2" },
      { node: task, shown_parent: "e1" },
    ];
    expect(ids(movableParents(task, project, deep))).toEqual(["p1", "e1"]);
  });

  it("stops at a cycle in the rows instead of looping", () => {
    const cyclic = [
      { node: epic, shown_parent: "e2" },
      { node: otherEpic, shown_parent: "e1" },
    ];
    expect(ids(movableParents(task, project, cyclic))).toEqual(["p1", "e1", "e2"]);
  });

  it("leaves out deleted nodes", () => {
    const gone = { ...otherEpic, tombstone: { deleted_at: 0, deleted_by: "u" } };
    expect(ids(movableParents(task, project, [{ node: gone, shown_parent: "p1" }]))).toEqual(["p1"]);
  });
});
