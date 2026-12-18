import { describe, expect, it } from "vitest";
import type { ItemRow_Serialize, Status_Serialize } from "@/lib/bindings.gen";
import { buildItems, extentOf, type GanttItem, lengthOf, sameItem, spanOf } from "./data";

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
