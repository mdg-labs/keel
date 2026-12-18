import { describe, expect, it } from "vitest";
import type { GanttItem } from "./data";
import {
  dateChange,
  draggedDates,
  isWithin,
  keyDates,
  resized,
  rowMove,
  shifted,
  storedMove,
  withDates,
  withMove,
} from "./edits";

const item = (id: string, over: Partial<GanttItem> = {}): GanttItem => ({
  id,
  parent: null,
  home: "p1",
  kind: "task",
  key: `KEEL-${id}`,
  title: id,
  start: null,
  due: null,
  category: "todo",
  overdue: false,
  violations: [],
  ...over,
});

describe("the dates a drag gives", () => {
  it("moves both dates by the same days, and the one date of an item that has one", () => {
    expect(shifted({ start: "2026-12-03", due: "2026-12-10" }, 3)).toEqual({ start: "2026-12-06", due: "2026-12-13" });
    expect(shifted({ start: null, due: "2026-12-10" }, -2)).toEqual({ start: null, due: "2026-12-08" });
    expect(shifted({ start: "2026-12-30", due: null }, 3)).toEqual({ start: "2027-01-02", due: null });
  });

  it("puts the left end on the start date and the right end on the due date, and gives an item the date it lacks", () => {
    const both = { start: "2026-12-03", due: "2026-12-10" };
    expect(resized(both, "left", "2026-12-01")).toEqual({ start: "2026-12-01", due: "2026-12-10" });
    expect(resized(both, "right", "2026-12-14")).toEqual({ start: "2026-12-03", due: "2026-12-14" });
    expect(resized({ start: null, due: "2026-12-12" }, "left", "2026-12-09")).toEqual({
      start: "2026-12-09",
      due: "2026-12-12",
    });
    expect(resized({ start: "2026-12-12", due: null }, "right", "2026-12-15")).toEqual({
      start: "2026-12-12",
      due: "2026-12-15",
    });
  });

  it("takes the left end of an item whose start is after its due date for its due date", () => {
    const inverted = { start: "2026-12-10", due: "2026-12-03" };
    expect(resized(inverted, "left", "2026-12-01")).toEqual({ start: "2026-12-10", due: "2026-12-01" });
    expect(resized(inverted, "right", "2026-12-14")).toEqual({ start: "2026-12-14", due: "2026-12-03" });
  });

  it("applies a drag of either kind", () => {
    const dates = { start: "2026-12-03", due: "2026-12-10" };
    expect(draggedDates(dates, { mode: "move", days: 1 })).toEqual({ start: "2026-12-04", due: "2026-12-11" });
    expect(draggedDates(dates, { mode: "resize", edge: "right", day: "2026-12-12" })).toEqual({
      start: "2026-12-03",
      due: "2026-12-12",
    });
  });
});

describe("the dates a key gives", () => {
  const dates = { start: "2026-12-03", due: "2026-12-04" };

  it("moves both dates a day, or the due date alone", () => {
    expect(keyDates(dates, "move-earlier")).toEqual({ dates: { start: "2026-12-02", due: "2026-12-03" } });
    expect(keyDates(dates, "move-later")).toEqual({ dates: { start: "2026-12-04", due: "2026-12-05" } });
    expect(keyDates(dates, "due-later")).toEqual({ dates: { start: "2026-12-03", due: "2026-12-05" } });
    expect(keyDates(dates, "due-earlier")).toEqual({ dates: { start: "2026-12-03", due: "2026-12-03" } });
  });

  it("says why the dates stay: no due date, or a due date that would go before the start", () => {
    expect(keyDates({ start: "2026-12-03", due: null }, "due-later")).toEqual({ stays: "it has no due date" });
    expect(keyDates({ start: "2026-12-03", due: "2026-12-03" }, "due-earlier")).toEqual({
      stays: "it cannot end before it starts",
    });
    // An item with no start date has none to go before.
    expect(keyDates({ start: null, due: "2026-12-03" }, "due-earlier")).toEqual({
      dates: { start: null, due: "2026-12-02" },
    });
  });
});

describe("the change of dates", () => {
  it("is one UpdateItem that sets the dates that changed and keeps the others", () => {
    const task = item("t", { start: "2026-12-03", due: "2026-12-10" });
    expect(dateChange(task, { start: "2026-12-03", due: "2026-12-12" })?.command).toEqual({
      type: "update_item",
      id: "t",
      start_date: { type: "keep" },
      due_date: { type: "set", value: "2026-12-12" },
    });
    expect(dateChange(item("u", { due: "2026-12-10" }), { start: "2026-12-08", due: "2026-12-10" })?.command).toMatchObject({
      start_date: { type: "set", value: "2026-12-08" },
      due_date: { type: "keep" },
    });
  });

  it("is none when the item holds the dates already", () => {
    expect(dateChange(item("t", { start: "2026-12-03", due: "2026-12-10" }), { start: "2026-12-03", due: "2026-12-10" })).toBeNull();
  });

  it("shows the dates on one item and leaves the others", () => {
    const items = [item("a", { start: "2026-12-01" }), item("b", { start: "2026-12-02" })];
    expect(withDates(items, "b", { start: "2026-12-09", due: null }, "2026-12-16").map((entry) => entry.start)).toEqual([
      "2026-12-01",
      "2026-12-09",
    ]);
  });

  it("works out again whether the item is overdue for the due date it is shown with, by the rule of the committed rows", () => {
    const today = "2026-12-16";
    const late = item("a", { start: "2026-12-01", due: "2026-12-10", overdue: true });
    const early = item("b", { start: "2026-12-01", due: "2026-12-20", overdue: false });
    const done = item("c", { due: "2026-12-10", category: "done", overdue: false });
    const overdueOf = (items: readonly GanttItem[], id: string) => items.find((entry) => entry.id === id)?.overdue;
    // A due date moved to today or later is not overdue any more, one moved before today is.
    expect(overdueOf(withDates([late, early], "a", { start: "2026-12-01", due: "2026-12-16" }, today), "a")).toBe(false);
    expect(overdueOf(withDates([late, early], "b", { start: "2026-12-01", due: "2026-12-15" }, today), "b")).toBe(true);
    // Without a due date it is not, and a done item never is.
    expect(overdueOf(withDates([late], "a", { start: "2026-12-01", due: null }, today), "a")).toBe(false);
    expect(overdueOf(withDates([done], "c", { start: null, due: "2026-12-01" }, today), "c")).toBe(false);
    // The other items are left as they are.
    expect(overdueOf(withDates([late, early], "b", { start: null, due: "2026-12-01" }, today), "a")).toBe(true);
  });
});

describe("the move of a row", () => {
  // Under the project: a, then b with children x and y, then c. A filter hides the parent of "orphan", which is shown at the top.
  const items = [
    item("a"),
    item("b"),
    item("x", { parent: "b", home: "b" }),
    item("y", { parent: "b", home: "b" }),
    item("orphan", { home: "hidden" }),
    item("c"),
  ];
  const byId = (id: string) => items.find((entry) => entry.id === id) as GanttItem;

  it("goes after the nearest row above the drop that is a child of the new parent, or first", () => {
    expect(rowMove(items, byId("c"), { parent: null, above: ["a"] }, "p1")?.command).toEqual({
      type: "move_item",
      id: "c",
      new_parent: "p1",
      place: { type: "after", value: "a" },
    });
    expect(rowMove(items, byId("c"), { parent: null, above: [] }, "p1")?.command).toMatchObject({ place: { type: "first" } });
    expect(rowMove(items, byId("c"), { parent: "b", above: ["x"] }, "p1")?.command).toEqual({
      type: "move_item",
      id: "c",
      new_parent: "b",
      place: { type: "after", value: "x" },
    });
  });

  it("does not name a row that a filter lifted to the top as a sibling, which is not a child of the project", () => {
    expect(rowMove(items, byId("a"), { parent: null, above: ["b", "orphan"] }, "p1")?.command).toMatchObject({
      place: { type: "after", value: "b" },
    });
    expect(rowMove(items, byId("c"), { parent: null, above: ["orphan"] }, "p1")?.command).toMatchObject({
      place: { type: "first" },
    });
  });

  it("is none when the row is dropped where it is", () => {
    expect(rowMove(items, byId("c"), { parent: null, above: ["a", "b"] }, "p1")).toBeNull();
    expect(rowMove(items, byId("a"), { parent: null, above: [] }, "p1")).toBeNull();
    expect(rowMove(items, byId("y"), { parent: "b", above: ["x"] }, "p1")).toBeNull();
  });

  it("is none when a row that a filter lifted to the top is dropped where it is drawn", () => {
    expect(rowMove(items, byId("orphan"), { parent: null, above: ["a", "b"] }, "p1")).toBeNull();
    expect(rowMove(items, byId("orphan"), { parent: null, above: ["a"] }, "p1")?.command).toMatchObject({
      new_parent: "p1",
      place: { type: "after", value: "a" },
    });
  });

  it("says where it goes, for the toast", () => {
    expect(rowMove(items, byId("c"), { parent: "b", above: [] }, "p1")?.where).toBe("under KEEL-b");
    expect(rowMove(items, byId("x"), { parent: null, above: [] }, "p1")?.where).toBe("to the top");
  });

  it("shows the row under its new parent and after the sibling it goes after", () => {
    const move = rowMove(items, byId("c"), { parent: "b", above: ["x"] }, "p1");
    expect(move).not.toBeNull();
    const shown = withMove(items, move as NonNullable<typeof move>, "b");
    expect(shown.map((entry) => `${entry.id}<${entry.parent}`)).toEqual([
      "a<null",
      "b<null",
      "x<b",
      "c<b",
      "y<b",
      "orphan<null",
    ]);
    expect(shown.find((entry) => entry.id === "c")?.home).toBe("b");
    const first = rowMove(items, byId("c"), { parent: "b", above: [] }, "p1");
    expect(withMove(items, first as NonNullable<typeof first>, "b").map((entry) => entry.id)).toEqual(["a", "b", "c", "x", "y", "orphan"]);
  });

  it("shows nothing for a row dropped inside itself, which the core refuses", () => {
    const move = rowMove(items, byId("b"), { parent: "x", above: [] }, "p1");
    expect(move).not.toBeNull();
    expect(withMove(items, move as NonNullable<typeof move>, "x")).toBe(items);
    expect(isWithin(items, "x", "b")).toBe(true);
    expect(isWithin(items, "a", "b")).toBe(false);
    expect(isWithin(items, null, "b")).toBe(false);
  });
});

describe("the move for the stored children of the new parent", () => {
  const items = [item("a"), item("m"), item("o")];
  const move = rowMove(items, items[1] as GanttItem, { parent: null, above: ["a", "o"] }, "p1");

  it("goes after the last row above the drop that is a stored child, not one that is only shown there", () => {
    expect(move && storedMove(move, ["a", "m", "x"])).toEqual({
      type: "move_item",
      id: "m",
      new_parent: "p1",
      place: { type: "after", value: "a" },
    });
  });

  it("goes first when no row above the drop is a stored child, and never after the item itself", () => {
    expect(move && storedMove(move, ["x", "m"])).toMatchObject({ place: { type: "first" } });
  });
});
