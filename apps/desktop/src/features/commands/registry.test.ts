import { describe, expect, it, vi } from "vitest";
import { type Action, createRegistry, DuplicateActionError, filterActions } from "./registry";

function action(id: string, title = id, extra: Partial<Action> = {}): Action {
  return { id, title, group: "Test", run: () => {}, ...extra };
}

describe("the registry", () => {
  it("lists the registered actions in the order they were registered", () => {
    const registry = createRegistry();
    registry.register([action("a"), action("b")]);
    registry.register([action("c")]);
    expect(registry.list().map((entry) => entry.id)).toEqual(["a", "b", "c"]);
  });

  it("rejects an action whose id is taken, and keeps the registered one", () => {
    const registry = createRegistry();
    const first = action("a", "First");
    registry.register([first]);
    expect(() => registry.register([action("a", "Second")])).toThrow(DuplicateActionError);
    expect(registry.list()).toEqual([first]);
  });

  it("registers none of a batch that holds a taken id or the same id twice", () => {
    const registry = createRegistry();
    registry.register([action("a")]);
    expect(() => registry.register([action("b"), action("a")])).toThrow(DuplicateActionError);
    expect(() => registry.register([action("c"), action("c")])).toThrow(DuplicateActionError);
    expect(registry.list().map((entry) => entry.id)).toEqual(["a"]);
  });

  it("names the id that was taken", () => {
    const registry = createRegistry();
    registry.register([action("a")]);
    expect(() => registry.register([action("a")])).toThrow(/"a"/);
  });

  it("removes exactly the actions of one registration, and frees their ids", () => {
    const registry = createRegistry();
    const removeFirst = registry.register([action("a"), action("b")]);
    registry.register([action("c")]);
    removeFirst();
    expect(registry.list().map((entry) => entry.id)).toEqual(["c"]);
    expect(() => registry.register([action("a")])).not.toThrow();
  });

  it("does not remove an action of another registration when a remover is called twice", () => {
    const registry = createRegistry();
    const remove = registry.register([action("a")]);
    remove();
    registry.register([action("a")]);
    remove();
    expect(registry.list().map((entry) => entry.id)).toEqual(["a"]);
  });

  it("tells subscribers of a change, and gives a new list only then", () => {
    const registry = createRegistry();
    const listener = vi.fn();
    const unsubscribe = registry.subscribe(listener);
    const before = registry.list();
    expect(registry.list()).toBe(before);
    const remove = registry.register([action("a")]);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(registry.list()).not.toBe(before);
    remove();
    expect(listener).toHaveBeenCalledTimes(2);
    unsubscribe();
    registry.register([action("b")]);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("does not tell subscribers when a registration is refused", () => {
    const registry = createRegistry();
    registry.register([action("a")]);
    const listener = vi.fn();
    registry.subscribe(listener);
    expect(() => registry.register([action("a")])).toThrow();
    expect(listener).not.toHaveBeenCalled();
  });
});

describe("filtering the actions", () => {
  const actions = [
    action("projects", "Go to project Keel", { keywords: ["open"] }),
    action("trash", "Go to trash"),
    action("theme", "Toggle theme", { keywords: ["dark", "light"] }),
  ];
  const ids = (text: string) => filterActions(actions, text).map((entry) => entry.id);

  it("keeps every action for text without a word", () => {
    expect(ids("")).toEqual(["projects", "trash", "theme"]);
    expect(ids("  - ")).toEqual(["projects", "trash", "theme"]);
  });

  it("matches words by prefix and ignores case", () => {
    expect(ids("TRA")).toEqual(["trash"]);
    expect(ids("go")).toEqual(["projects", "trash"]);
  });

  it("needs every word, in any order", () => {
    expect(ids("trash go")).toEqual(["trash"]);
    expect(ids("go theme")).toEqual([]);
  });

  it("matches the keywords too", () => {
    expect(ids("dark")).toEqual(["theme"]);
  });

  it("does not match in the middle of a word", () => {
    expect(ids("rash")).toEqual([]);
  });
});
