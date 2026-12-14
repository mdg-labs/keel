import { describe, expect, it, vi } from "vitest";
import type { Command_Deserialize, Command_Serialize, Executed_Serialize } from "@/lib/bindings.gen";
import { UndoSession } from "./session";
import { UNDO_LIMIT, UndoStack } from "./stack";

const restore = (id: string): Command_Serialize => ({ type: "restore_project", id });
const remove = (id: string): Command_Serialize => ({ type: "delete_project", id });

describe("the undo stack", () => {
  it("takes entries last in, first out, and keeps the redo of an undo for the next redo", () => {
    const stack = new UndoStack();
    stack.record("c1", restore("p1"));
    stack.record("c2", restore("p2"));
    expect(stack.takeUndo()).toEqual({ id: "c2", command: restore("p2") });
    stack.pushRedo("c3", remove("p2"));
    expect(stack.canRedo).toBe(true);
    expect(stack.takeRedo()).toEqual({ id: "c3", command: remove("p2") });
    expect(stack.canRedo).toBe(false);
    expect(stack.takeUndo()).toEqual({ id: "c1", command: restore("p1") });
    expect(stack.takeUndo()).toBeUndefined();
    expect(stack.canUndo).toBe(false);
  });

  it("puts the undo of a redo back on the undo stack without clearing the redo stack", () => {
    const stack = new UndoStack();
    stack.pushRedo("r1", remove("p1"));
    stack.pushRedo("r2", remove("p2"));
    stack.pushUndo("u1", restore("p2"));
    expect(stack.canUndo).toBe(true);
    expect(stack.takeRedo()?.id).toBe("r2");
    expect(stack.takeRedo()?.id).toBe("r1");
  });

  it("clears the redo stack when a new command is recorded", () => {
    const stack = new UndoStack();
    stack.record("c1", restore("p1"));
    stack.takeUndo();
    stack.pushRedo("c2", remove("p1"));
    expect(stack.canRedo).toBe(true);
    stack.record("c3", restore("p3"));
    expect(stack.canRedo).toBe(false);
    expect(stack.canUndo).toBe(true);
  });

  it("drops the oldest entry past the bound, on each stack", () => {
    const stack = new UndoStack();
    for (let n = 0; n < UNDO_LIMIT + 1; n += 1) stack.record(`c${n}`, restore(`p${n}`));
    const undone: string[] = [];
    for (let entry = stack.takeUndo(); entry; entry = stack.takeUndo()) undone.push(entry.id);
    expect(undone).toHaveLength(UNDO_LIMIT);
    expect(undone[0]).toBe(`c${UNDO_LIMIT}`);
    expect(undone.at(-1)).toBe("c1");

    for (let n = 0; n < UNDO_LIMIT + 1; n += 1) stack.pushRedo(`r${n}`, remove(`p${n}`));
    let redone = 0;
    let last = "";
    for (let entry = stack.takeRedo(); entry; entry = stack.takeRedo()) {
      redone += 1;
      last = entry.id;
    }
    expect(redone).toBe(UNDO_LIMIT);
    expect(last).toBe("r1");
  });

  it("neither records a command without an inverse nor clears anything for it", () => {
    const stack = new UndoStack();
    stack.record("c1", restore("p1"));
    stack.takeUndo();
    stack.pushRedo("c2", remove("p1"));
    stack.record("c3", restore("p2"));
    stack.pushRedo("c4", remove("p2"));
    const generation = stack.generation;
    const listener = vi.fn();
    stack.subscribe(listener);
    expect(stack.record("c5", null)).toBe(false);
    expect(stack.record("c6", undefined)).toBe(false);
    expect(stack.canRedo).toBe(true);
    expect(stack.isNext("c3")).toBe(true);
    expect(stack.generation).toBe(generation);
    expect(listener).not.toHaveBeenCalled();
  });

  it("forgets both stacks when it is cleared, and says so to a run that is on its way", () => {
    const stack = new UndoStack();
    stack.record("c1", restore("p1"));
    stack.pushRedo("c2", remove("p1"));
    const generation = stack.generation;
    stack.clear();
    expect(stack.canUndo).toBe(false);
    expect(stack.canRedo).toBe(false);
    expect(stack.generation).not.toBe(generation);
  });

  it("tells subscribers about each change until they stop", () => {
    const stack = new UndoStack();
    const listener = vi.fn();
    const stop = stack.subscribe(listener);
    stack.record("c1", restore("p1"));
    stack.takeUndo();
    expect(listener).toHaveBeenCalledTimes(2);
    stop();
    stack.clear();
    expect(listener).toHaveBeenCalledTimes(2);
  });
});

function executed(id: string, inverse: Command_Serialize | null): Executed_Serialize {
  return {
    command_id: id,
    change: { peer: "1", counter: 1 },
    version: "01",
    created: [],
    changed: [],
    inverse,
  };
}

/** A promise that settles when the test says so. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function session(
  replay: (command: Command_Deserialize) => Promise<Executed_Serialize>,
  switching: () => boolean = () => false,
) {
  const stack = new UndoStack();
  const failed = vi.fn();
  const replayed = vi.fn();
  return {
    stack,
    failed,
    replayed,
    session: new UndoSession(stack, { replay, failed, replayed, switching }),
  };
}

describe("an undo session", () => {
  it("runs the inverse and keeps the inverse it returns for a redo, then for an undo again", async () => {
    const replay = vi.fn(async (command: Command_Deserialize) =>
      executed("r", command.type === "restore_project" ? remove("p1") : restore("p1")),
    );
    const { stack, session: undoing } = session(replay);
    undoing.record(executed("c1", restore("p1")));
    await undoing.undo();
    expect(replay).toHaveBeenLastCalledWith(restore("p1"));
    expect(stack.canUndo).toBe(false);
    expect(stack.canRedo).toBe(true);
    await undoing.redo();
    expect(replay).toHaveBeenLastCalledWith(remove("p1"));
    expect(stack.canRedo).toBe(false);
    expect(stack.canUndo).toBe(true);
  });

  it("does nothing for an empty stack", async () => {
    const replay = vi.fn();
    const { session: undoing } = session(replay);
    await undoing.undo();
    await undoing.redo();
    expect(replay).not.toHaveBeenCalled();
  });

  it("ignores a request while a run is on its way", async () => {
    const running = deferred<Executed_Serialize>();
    const replay = vi.fn(() => running.promise);
    const { stack, session: undoing } = session(replay);
    undoing.record(executed("c1", restore("p1")));
    undoing.record(executed("c2", restore("p2")));
    const first = undoing.undo();
    expect(undoing.busy).toBe(true);
    await undoing.undo();
    await undoing.redo();
    expect(replay).toHaveBeenCalledTimes(1);
    expect(stack.isNext("c1")).toBe(true);
    running.resolve(executed("r1", null));
    await first;
    expect(undoing.busy).toBe(false);
  });

  it("ignores a request, and keeps its entries, while the app is switching workspace", async () => {
    let switching = true;
    const replay = vi.fn(async () => executed("r1", restore("p1")));
    const { stack, session: undoing } = session(replay, () => switching);
    undoing.record(executed("c1", restore("p1")));
    await undoing.undo();
    await undoing.undo("c1");
    await undoing.redo();
    expect(replay).not.toHaveBeenCalled();
    expect(stack.isNext("c1")).toBe(true);
    switching = false;
    await undoing.undo();
    expect(replay).toHaveBeenCalledTimes(1);
  });

  it("does not keep the counter-entry of a run when a user command was recorded meanwhile", async () => {
    const running = deferred<Executed_Serialize>();
    const { stack, session: undoing } = session(() => running.promise);
    undoing.record(executed("c1", restore("p1")));
    const run = undoing.undo();
    undoing.record(executed("c2", restore("p2")));
    running.resolve(executed("r1", remove("p1")));
    await run;
    expect(stack.canRedo).toBe(false);
    expect(stack.isNext("c2")).toBe(true);
  });

  it("does not keep the counter-entry of a run when the stacks were cleared meanwhile", async () => {
    const running = deferred<Executed_Serialize>();
    const { stack, session: undoing } = session(() => running.promise);
    undoing.record(executed("c1", restore("p1")));
    const run = undoing.undo();
    stack.clear();
    running.resolve(executed("r1", remove("p1")));
    await run;
    expect(stack.canRedo).toBe(false);
    expect(stack.canUndo).toBe(false);
  });

  it("drops a refused inverse, reports it, and leaves the other entries", async () => {
    const refusal = new Error("invalid: project p2 is deleted");
    const replay = vi.fn().mockRejectedValueOnce(refusal);
    const { stack, failed, session: undoing } = session(replay);
    undoing.record(executed("c1", restore("p1")));
    undoing.record(executed("c2", restore("p2")));
    await undoing.undo();
    expect(failed).toHaveBeenCalledWith("undo", refusal);
    expect(stack.isNext("c2")).toBe(false);
    expect(stack.isNext("c1")).toBe(true);
    expect(stack.canRedo).toBe(false);
    expect(undoing.busy).toBe(false);
  });

  it("keeps no redo for an undo that cannot be redone", async () => {
    const { stack, session: undoing } = session(async () => executed("r1", null));
    undoing.record(executed("c1", restore("p1")));
    await undoing.undo();
    expect(stack.canRedo).toBe(false);
  });

  it("undoes a named command only while it is the next one", async () => {
    const replay = vi.fn(async () => executed("r", null));
    const { session: undoing } = session(replay);
    undoing.record(executed("c1", restore("p1")));
    undoing.record(executed("c2", restore("p2")));
    await undoing.undo("c1");
    expect(replay).not.toHaveBeenCalled();
    await undoing.undo("c2");
    expect(replay).toHaveBeenCalledWith(restore("p2"));
  });
});
