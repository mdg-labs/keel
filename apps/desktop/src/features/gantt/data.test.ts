import { describe, expect, it } from "vitest";
import type { ItemRow_Serialize, Status_Serialize } from "@/lib/bindings.gen";
import {
  buildItems,
  dayOf,
  daysBetween,
  extentOf,
  type GanttItem,
  dateOf,
  lengthOf,
  nearerTheEnd,
  sameItem,
  spanOf,
} from "./data";

const STATUSES = new Map<string, Status_Serialize>([
  ["todo", { id: "todo", name: "To do", category: "todo", color: "#000", rank: "1", tombstone: null }],
  ["done", { id: "done", name: "Done", category: "done", color: "#000", rank: "2", tombstone: null }],
]);

function row(
  id: string,
  parent: string | null,
  extra: { start?: string; due?: string; status?: string; kind?: string } = {},
): ItemRow_Serialize {
  return {
    node: {
      id,
      kind: extra.kind ?? "task",
      title: `Item ${id}`,
      key: `KEEL-${id}`,
      start_date: extra.start ?? null,
      due_date: extra.due ?? null,
    },
    shown_status: extra.status ?? "todo",
    shown_parent: parent,
    project: "p",
  } as unknown as ItemRow_Serialize;
}

describe("the outline", () => {
  it("puts the children of each parent in the order of the tree, which a move changes and the rank does not", () => {
    // The rows come in the order of the ranks; the tree has `c` first under `a` and `e` first at the top.
    const rows = [row("a", "p"), row("b", "a"), row("c", "a"), row("e", "p"), row("d", "a")];
    const order = new Map([
      ["p", new Map([["e", 0], ["a", 1]])],
      ["a", new Map([["c", 0], ["d", 1], ["b", 2]])],
    ]);
    const items = buildItems(rows, STATUSES, "2026-12-16", order);
    expect(items.map((item) => item.id)).toEqual(["e", "a", "c", "d", "b"]);
    // A parent the tree order has no list for keeps the order of the rows, and so do rows it does not know.
    const partial = buildItems(rows, STATUSES, "2026-12-16", new Map([["a", new Map([["d", 0]])]]));
    expect(partial.map((item) => item.id)).toEqual(["a", "d", "b", "c", "e"]);
  });

  it("names the node each item is under in the tree, the project for an item at the top", () => {
    const items = buildItems([row("a", "p"), row("b", "a"), row("x", "hidden")], STATUSES, "2026-12-16");
    expect(items.map((item) => `${item.id}:${item.parent}:${item.home}`)).toEqual(["a:null:p", "b:a:a", "x:null:hidden"]);
  });

  it("puts every parent before its children and keeps the order of the rows among siblings", () => {
    const items = buildItems(
      [row("a", "p"), row("c", "b"), row("b", "a"), row("e", "p"), row("d", "a"), row("f", "b")],
      STATUSES,
      "2026-12-16",
    );
    expect(items.map((item) => `${item.id}<${item.parent}`)).toEqual([
      "a<null",
      "b<a",
      "c<b",
      "f<b",
      "d<a",
      "e<null",
    ]);
  });

  it("puts an item whose parent is not in the rows at the top, and loses none to a cycle", () => {
    const items = buildItems([row("x", "hidden"), row("y", "z"), row("z", "y")], STATUSES, "2026-12-16");
    expect(items.map((item) => item.id).sort()).toEqual(["x", "y", "z"]);
    expect(items.find((item) => item.id === "x")?.parent).toBeNull();
  });

  it("takes the category of the shown status, and marks an item past its due day that is not done", () => {
    const items = buildItems(
      [
        row("late", null, { due: "2026-12-01" }),
        row("finished", null, { due: "2026-12-01", status: "done" }),
        row("today", null, { due: "2026-12-16" }),
        row("none", null, { status: "gone" }),
      ],
      STATUSES,
      "2026-12-16",
    );
    expect(items.map((item) => [item.id, item.category, item.overdue])).toEqual([
      ["late", "todo", true],
      ["finished", "done", false],
      ["today", "todo", false],
      ["none", null, false],
    ]);
  });
});

describe("the days of a bar", () => {
  it("is the span of both dates, a day for one date and none without", () => {
    expect(spanOf({ start: "2026-12-03", due: "2026-12-10" })).toEqual({ first: "2026-12-03", last: "2026-12-10" });
    expect(spanOf({ start: "2026-12-03", due: null })).toEqual({ first: "2026-12-03", last: "2026-12-03" });
    expect(spanOf({ start: null, due: "2026-12-10" })).toEqual({ first: "2026-12-10", last: "2026-12-10" });
    expect(spanOf({ start: null, due: null })).toBeNull();
    expect(spanOf({ start: "2026-12-10", due: "2026-12-03" })).toEqual({ first: "2026-12-03", last: "2026-12-10" });
  });

  it("counts the days it covers across a month and a year end", () => {
    expect(lengthOf({ first: "2026-12-03", last: "2026-12-03" })).toBe(1);
    expect(lengthOf({ first: "2026-12-28", last: "2027-01-05" })).toBe(9);
  });

  it("counts the days of years 0001 to 0099 as they are, and not as 1900 to 1999", () => {
    expect(lengthOf({ first: "0099-12-31", last: "0100-01-01" })).toBe(2);
    expect(daysBetween("0099-12-31", "0100-01-01")).toBe(1);
    expect(daysBetween("0001-01-01", "0001-01-31")).toBe(30);
    expect(dateOf("0099-12-31").getFullYear()).toBe(99);
    expect(dateOf("0099-12-31", 1).getFullYear()).toBe(100);
    expect(dateOf("0099-12-31", 1).getMonth()).toBe(0);
    expect(dateOf("0099-12-31").getHours()).toBe(0);
  });

  it("is the extent of the bars of a set of items", () => {
    const item = (start: string | null, due: string | null) => ({ start, due }) as GanttItem;
    expect(extentOf([item(null, null)])).toBeNull();
    expect(extentOf([item("2026-12-03", null), item(null, "2026-12-30"), item(null, null)])).toEqual({
      first: "2026-12-03",
      last: "2026-12-30",
    });
  });

  it("tells whether two items draw the same", () => {
    const [a] = buildItems([row("a", null, { start: "2026-12-01" })], STATUSES, "2026-12-16") as [GanttItem];
    expect(sameItem(a, { ...a })).toBe(true);
    expect(sameItem(a, { ...a, due: "2026-12-02" })).toBe(false);
    expect(sameItem(a, { ...a, category: "done" })).toBe(false);
    expect(sameItem(a, { ...a, parent: "b" })).toBe(false);
    expect(sameItem(a, { ...a, title: "Other" })).toBe(false);
  });
});

describe("days of a drag", () => {
  it("reads the day a local time is nearest to", () => {
    expect(dayOf(new Date(2026, 11, 17, 0, 0))).toBe("2026-12-17");
    expect(dayOf(new Date(2026, 11, 17, 11, 59))).toBe("2026-12-17");
    expect(dayOf(new Date(2026, 11, 17, 12, 1))).toBe("2026-12-18");
    expect(dayOf(new Date(2026, 11, 31, 23, 0))).toBe("2027-01-01");
  });

  it("goes to the later midnight halfway between two, whatever the length of the day", () => {
    const hour = 3_600_000;
    // A day of 25 hours, where the clocks go back: noon and a half is halfway.
    expect(nearerTheEnd(12.4 * hour, 0, 25 * hour)).toBe(false);
    expect(nearerTheEnd(12.5 * hour, 0, 25 * hour)).toBe(true);
    expect(nearerTheEnd(12.6 * hour, 0, 25 * hour)).toBe(true);
    // A day of 23 hours, where they go forward.
    expect(nearerTheEnd(11.4 * hour, 0, 23 * hour)).toBe(false);
    expect(nearerTheEnd(11.5 * hour, 0, 23 * hour)).toBe(true);
    // The ordinary day: noon is halfway.
    expect(nearerTheEnd(12 * hour, 0, 24 * hour)).toBe(true);
    expect(nearerTheEnd(12 * hour - 1, 0, 24 * hour)).toBe(false);
  });

  it("reads the day of a time between the midnights of its own day, in any year", () => {
    expect(dayOf(dateOf("2026-03-29"))).toBe("2026-03-29");
    expect(dayOf(dateOf("2026-10-25"))).toBe("2026-10-25");
    expect(dayOf(dateOf("2026-10-25", 1))).toBe("2026-10-26");
    expect(dayOf(dateOf("0099-12-31", 1))).toBe("0100-01-01");
    expect(dayOf(dateOf("0050-06-15"))).toBe("0050-06-15");
  });

  it("counts the whole days between two days, in either direction", () => {
    expect(daysBetween("2026-12-03", "2026-12-06")).toBe(3);
    expect(daysBetween("2026-12-06", "2026-12-03")).toBe(-3);
    expect(daysBetween("2026-12-28", "2027-01-02")).toBe(5);
    expect(daysBetween("2026-03-28", "2026-03-30")).toBe(2);
  });
});
