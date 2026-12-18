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

function inScope(scope: Binding["scope"], id: string, ...keys: string[]): Binding {
  return { ...binding(id, ...keys), scope };
}

describe("the keymap", () => {
  it("gives no two actions the same shortcut, and no shortcut that begins another", () => {
    expect(findConflicts(KEYMAP)).toEqual([]);
  });

  it("has the keys of the board, which the duplicate check covers", () => {
    const board = KEYMAP.filter((entry) => entry.scope === "board");
    expect(board.map((entry) => entry.id)).toEqual([
      "board:next-card",
      "board:previous-card",
      "board:previous-column",
      "board:next-column",
      "board:open",
      "board:move-up",
      "board:move-down",
      "board:move-left",
      "board:move-right",
    ]);
    expect(findConflicts([...KEYMAP, inScope("board", "board:extra", "alt+ArrowUp")])).toEqual([
      {
        keys: "alt+ArrowUp",
        other: "alt+ArrowUp",
        ids: ["board:move-up", "board:extra"],
      },
    ]);
  });

  it("has the keys of the calendar, which the duplicate check covers and the board's keys do not clash with", () => {
    const calendar = KEYMAP.filter((entry) => entry.scope === "calendar");
    expect(calendar.map((entry) => entry.id)).toEqual([
      "calendar:previous-day",
      "calendar:next-day",
      "calendar:previous-week",
      "calendar:next-week",
      "calendar:week-start",
      "calendar:week-end",
      "calendar:previous-period",
      "calendar:next-period",
      "calendar:open-day",
      "calendar:move-earlier",
      "calendar:move-later",
      "calendar:move-week-earlier",
      "calendar:move-week-later",
      "calendar:due-earlier",
      "calendar:due-later",
    ]);
    expect(KEYMAP.find((entry) => entry.id === "view:calendar")?.keys).toEqual(["g c"]);
    expect(
      findConflicts([...KEYMAP, inScope("calendar", "calendar:extra", "PageDown")]).map(
        (conflict) => conflict.ids,
      ),
    ).toEqual([["calendar:next-period", "calendar:extra"]]);
  });

  it("has the keys of the Gantt rows and links, which the duplicate check covers and the other views' keys do not clash with", () => {
    const gantt = KEYMAP.filter((entry) => entry.scope === "gantt");
    expect(gantt.map((entry) => entry.id)).toEqual([
      "gantt:next-row",
      "gantt:previous-row",
      "gantt:first-row",
      "gantt:last-row",
      "gantt:open",
      "gantt:move-earlier",
      "gantt:move-later",
      "gantt:due-earlier",
      "gantt:due-later",
      "gantt:remove-link",
    ]);
    expect(KEYMAP.find((entry) => entry.id === "view:gantt")?.keys).toEqual(["g t"]);
    expect(findConflicts(KEYMAP)).toEqual([]);
    expect(
      findConflicts([...KEYMAP, inScope("gantt", "gantt:extra", "Home")]).map(
        (conflict) => conflict.ids,
      ),
    ).toEqual([["gantt:first-row", "gantt:extra"]]);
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

  it("allows the same keys in two views, which are never on screen together", () => {
    expect(findConflicts([inScope("list", "a", "j"), inScope("board", "b", "j")])).toEqual([]);
  });

  it("reports the keys of a view that a global shortcut or a second binding of the view takes", () => {
    expect(findConflicts([inScope("board", "a", "c"), binding("b", "c")])).toHaveLength(1);
    expect(
      findConflicts([inScope("board", "a", "j"), inScope("board", "b", "j")]),
    ).toHaveLength(1);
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
