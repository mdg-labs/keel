import { describe, expect, it } from "vitest";
import {
  type Binding,
  findConflicts,
  KEYMAP,
  keysLabel,
  shortcutOf,
  stepLabel,
  stepsOf,
} from "./keymap";

function binding(id: string, ...keys: string[]): Binding {
  return { id, title: id, group: "Test", scope: "global", keys };
}

describe("the keymap", () => {
  it("gives no two actions the same shortcut, and no shortcut that begins another", () => {
    expect(findConflicts(KEYMAP)).toEqual([]);
  });

  it("has every binding under an ID of its own", () => {
    const ids = KEYMAP.map((entry) => entry.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("has a key for every binding", () => {
    for (const entry of KEYMAP) expect(entry.keys.length, entry.id).toBeGreaterThan(0);
  });
});

describe("finding conflicts", () => {
  it("reports two actions that share a shortcut", () => {
    const conflicts = findConflicts([binding("a", "c"), binding("b", "x", "c")]);
    expect(conflicts).toEqual([{ keys: "c", other: "c", ids: ["a", "b"] }]);
  });

  it("reports a shortcut that is the beginning of a sequence", () => {
    const conflicts = findConflicts([binding("a", "g"), binding("b", "g l")]);
    expect(conflicts).toEqual([{ keys: "g", other: "g l", ids: ["a", "b"] }]);
  });

  it("reports the same sequence under two actions", () => {
    expect(findConflicts([binding("a", "g l"), binding("b", "g l")])).toHaveLength(1);
  });

  it("allows sequences that share only their first key, and keys that differ in a modifier", () => {
    expect(
      findConflicts([binding("a", "g l"), binding("b", "g b"), binding("c", "z", "ctrl+z")]),
    ).toEqual([]);
  });

  it("finds a conflict between a binding and one that is listed after others", () => {
    const bindings = [...KEYMAP, binding("extra", "g l")];
    expect(findConflicts(bindings).map((conflict) => conflict.ids)).toEqual([
      ["view:list", "extra"],
    ]);
  });
});

describe("the labels of keys", () => {
  it("names a step's keys", () => {
    expect(stepLabel("ctrl+k")).toEqual(["Ctrl", "K"]);
    expect(stepLabel("ArrowDown")).toEqual(["↓"]);
    expect(stepLabel("Escape")).toEqual(["Esc"]);
    expect(stepLabel("?")).toEqual(["?"]);
    expect(stepLabel("Delete")).toEqual(["Delete"]);
  });

  it("lists the keys of a sequence in order", () => {
    expect(stepsOf("g l")).toEqual(["g", "l"]);
    expect(keysLabel("g l")).toEqual(["G", "L"]);
  });

  it("gives an action the label of its first way to press it, and none without a binding", () => {
    expect(shortcutOf("new-item")).toEqual(["C"]);
    expect(shortcutOf("view:board")).toEqual(["G", "B"]);
    expect(shortcutOf("toggle-theme")).toBeUndefined();
  });
});
