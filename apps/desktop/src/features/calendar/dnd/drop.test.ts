import { describe, expect, it } from "vitest";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { node } from "@/test/mock-core";
import { apply, changeOf, datesText, keyGesture, withPending } from "./drop";

function row(dates: { start?: string; due?: string }, id = "x"): ItemRow_Serialize {
  const item = node(id, "task", `KEEL-${id}`, `Item ${id}`);
  item.start_date = dates.start ?? null;
  item.due_date = dates.due ?? null;
  return { node: item, shown_status: null, shown_parent: "p1", project: "p1" };
}

describe("applying a gesture to the dates", () => {
  it("moves both dates of a span by the same days, so its length stays", () => {
    expect(apply({ start: "2026-12-09", due: "2026-12-16" }, { type: "move", by: 3 })).toEqual({
      start: "2026-12-12",
      due: "2026-12-19",
    });
    expect(apply({ start: "2026-12-30", due: "2027-01-02" }, { type: "move", by: -35 })).toEqual({
      start: "2026-11-25",
      due: "2026-11-28",
    });
  });

  it("moves the one date of an item that has one", () => {
    expect(apply({ start: null, due: "2026-12-10" }, { type: "move", by: 4 })).toEqual({
      start: null,
      due: "2026-12-14",
    });
    expect(apply({ start: "2026-12-03", due: null }, { type: "move", by: -2 })).toEqual({
      start: "2026-12-01",
      due: null,
    });
  });

  it("puts an edge on a day and leaves the other date alone", () => {
    const span = { start: "2026-12-09", due: "2026-12-16" };
    expect(apply(span, { type: "start", to: "2026-12-05" })).toEqual({ ...span, start: "2026-12-05" });
    expect(apply(span, { type: "due", to: "2026-12-20" })).toEqual({ ...span, due: "2026-12-20" });
  });

  it("stops an edge at the other one, so the start stays on or before the due date", () => {
    const span = { start: "2026-12-09", due: "2026-12-16" };
    expect(apply(span, { type: "start", to: "2026-12-30" })).toEqual({
      start: "2026-12-16",
      due: "2026-12-16",
    });
    expect(apply(span, { type: "due", to: "2026-12-01" })).toEqual({
      start: "2026-12-09",
      due: "2026-12-09",
    });
  });

  it("leaves an edge the item does not have", () => {
    const dueOnly = { start: null, due: "2026-12-10" };
    expect(apply(dueOnly, { type: "start", to: "2026-12-01" })).toBe(dueOnly);
    const startOnly = { start: "2026-12-10", due: null };
    expect(apply(startOnly, { type: "due", to: "2026-12-20" })).toBe(startOnly);
  });
});

describe("the change of an item", () => {
  it("is one update_item that sets both dates of a moved span", () => {
    const change = changeOf(row({ start: "2026-12-09", due: "2026-12-16" }), { type: "move", by: 2 });
    expect(change?.command).toEqual({
      type: "update_item",
      id: "x",
      start_date: { type: "set", value: "2026-12-11" },
      due_date: { type: "set", value: "2026-12-18" },
    });
    expect(change?.after).toEqual({ start: "2026-12-11", due: "2026-12-18" });
  });

  it("sets the date of an item with one date and keeps the other", () => {
    expect(changeOf(row({ due: "2026-12-10" }), { type: "move", by: -1 })?.command).toEqual({
      type: "update_item",
      id: "x",
      start_date: { type: "keep" },
      due_date: { type: "set", value: "2026-12-09" },
    });
  });

  it("changes only the edge that is dragged", () => {
    const span = row({ start: "2026-12-09", due: "2026-12-16" });
    expect(changeOf(span, { type: "start", to: "2026-12-07" })?.command).toEqual({
      type: "update_item",
      id: "x",
      start_date: { type: "set", value: "2026-12-07" },
      due_date: { type: "keep" },
    });
    expect(changeOf(span, { type: "due", to: "2026-12-18" })?.command).toEqual({
      type: "update_item",
      id: "x",
      start_date: { type: "keep" },
      due_date: { type: "set", value: "2026-12-18" },
    });
  });

  it("is none when the dates would stay: a drop on the day it was picked up on, or an edge at its limit", () => {
    const span = row({ start: "2026-12-09", due: "2026-12-16" });
    expect(changeOf(span, { type: "move", by: 0 })).toBeNull();
    expect(changeOf(span, { type: "start", to: "2026-12-09" })).toBeNull();
    expect(changeOf(span, { type: "due", to: "2026-12-16" })).toBeNull();
    const one = row({ start: "2026-12-09", due: "2026-12-09" });
    expect(changeOf(one, { type: "start", to: "2026-12-20" })).toBeNull();
    expect(changeOf(one, { type: "due", to: "2026-12-01" })).toBeNull();
  });
});

describe("the gesture of a key", () => {
  it("moves by a day or a week", () => {
    const item = row({ due: "2026-12-10" });
    expect(keyGesture(item, "move-earlier")).toEqual({ gesture: { type: "move", by: -1 } });
    expect(keyGesture(item, "move-later")).toEqual({ gesture: { type: "move", by: 1 } });
    expect(keyGesture(item, "move-week-earlier")).toEqual({ gesture: { type: "move", by: -7 } });
    expect(keyGesture(item, "move-week-later")).toEqual({ gesture: { type: "move", by: 7 } });
  });

  it("moves the due date by a day", () => {
    const span = row({ start: "2026-12-09", due: "2026-12-16" });
    expect(keyGesture(span, "due-later")).toEqual({ gesture: { type: "due", to: "2026-12-17" } });
    expect(keyGesture(span, "due-earlier")).toEqual({ gesture: { type: "due", to: "2026-12-15" } });
  });

  it("stays where it is for a due date that is not there, or would go before the start", () => {
    expect(keyGesture(row({ start: "2026-12-03" }), "due-later")).toEqual({
      stays: "it has no due date",
    });
    expect(keyGesture(row({ start: "2026-12-09", due: "2026-12-09" }), "due-earlier")).toEqual({
      stays: "it cannot end before it starts",
    });
  });
});

describe("the dates shown", () => {
  it("shows the pending dates in place of the ones the item holds, and nothing else", () => {
    const rows = [row({ due: "2026-12-10" }, "a"), row({ due: "2026-12-11" }, "b")];
    expect(withPending(rows, null)).toBe(rows);
    const shown = withPending(rows, { id: "a", dates: { start: "2026-12-12", due: "2026-12-13" } });
    expect(shown[0]?.node).toMatchObject({ start_date: "2026-12-12", due_date: "2026-12-13" });
    expect(shown[1]).toBe(rows[1]);
    expect(rows[0]?.node.start_date).toBeNull();
  });

  it("says one day, or a span from one day to another", () => {
    expect(datesText({ start: null, due: "2026-12-10" })).toBe(datesText({ start: "2026-12-10", due: "2026-12-10" }));
    expect(datesText({ start: "2026-12-09", due: "2026-12-16" })).toMatch(/ to /);
  });
});
