import { describe, expect, it } from "vitest";
import type { Condition } from "./ast";
import { MAX_FILTER_NODES } from "./ast";
import { conditionsOf, parseFilterParam, parseGroup, toFilterParam } from "./url";

/** One of every condition type, negated and not, with every optional part. */
const EVERY_CONDITION: Condition[] = [
  { field: "status", is: ["s1", "s2"] },
  { not: true, field: "status", is: ["s3"] },
  { field: "category", is: ["todo", "in_progress", "done"] },
  { not: true, field: "category", is: ["done"] },
  { field: "assignee", is: ["u1"], unassigned: true },
  { not: true, field: "assignee", is: [], unassigned: true },
  { field: "priority", is: ["urgent", "low"], none: true },
  { not: true, field: "priority", is: ["medium"] },
  { field: "kind", is: ["epic", "task", "subtask"] },
  { field: "start", date: { op: "before", date: "2026-05-01" } },
  { field: "start", date: { op: "after", date: "2026-05-01" } },
  { field: "due", date: { op: "between", from: "2026-05-01", to: "2026-05-31" } },
  { field: "due", date: { op: "empty" } },
  { not: true, field: "due", date: { op: "overdue" } },
  { field: "due", date: { op: "next7" } },
  { field: "start", date: { op: "next7" } },
  { field: "title", contains: "login" },
  { not: true, field: "title", contains: "wip" },
  { field: "custom", fieldId: "f1", op: { type: "is_empty" } },
  { field: "custom", fieldId: "f1", op: { type: "text", op: "contains", value: "acme" } },
  { not: true, field: "custom", fieldId: "f2", op: { type: "number", op: "greater_or_equal", value: 2.5 } },
  { field: "custom", fieldId: "f3", op: { type: "date", date: { type: "between", from: "2026-05-01", to: "2026-05-31" } } },
  { field: "custom", fieldId: "f3", op: { type: "date", date: { type: "empty" } } },
  { field: "custom", fieldId: "f4", op: { type: "options", options: ["f4-o1", "f4-o2"] } },
  { field: "custom", fieldId: "f5", op: { type: "people", people: ["u1"] } },
  { not: true, field: "custom", fieldId: "f6", op: { type: "checkbox", value: false } },
];

/** What the router hands over: the value of the `filter` parameter after the URL's JSON was read. */
const through = (value: unknown) => JSON.parse(JSON.stringify(value));

describe("the filter parameter", () => {
  it("round-trips every condition type, negated and not, through the URL's JSON", () => {
    const param = toFilterParam(EVERY_CONDITION);
    expect(parseFilterParam(through(param))).toEqual(param);
    expect(conditionsOf(parseFilterParam(through(param)))).toEqual(EVERY_CONDITION);
  });

  it("round-trips each condition alone", () => {
    for (const condition of EVERY_CONDITION) {
      const param = toFilterParam([condition]);
      expect(conditionsOf(parseFilterParam(through(param)))).toEqual([condition]);
    }
  });

  it("is versioned plain JSON", () => {
    expect(toFilterParam([{ field: "status", is: ["s1"] }])).toEqual({
      v: 1,
      all: [{ field: "status", is: ["s1"] }],
    });
  });

  it("is left out for the empty filter", () => {
    expect(toFilterParam([])).toBeUndefined();
    expect(conditionsOf(undefined)).toEqual([]);
    expect(parseFilterParam({ v: 1, all: [] })).toBeUndefined();
  });

  it("drops what is not a filter, a version it does not know, and a hand-edited string", () => {
    for (const value of [undefined, null, "status", 3, [], { v: 2, all: [] }, { all: [] }, { v: 1 }]) {
      expect(parseFilterParam(value)).toBeUndefined();
    }
  });

  it("drops the conditions it cannot read and keeps the others", () => {
    const parsed = parseFilterParam({
      v: 1,
      all: [
        { field: "nonsense", is: ["x"] },
        { field: "status", is: [] },
        { field: "status", is: [3, "", null] },
        { field: "due", date: { op: "before", date: "2026-02-30" } },
        { field: "due", date: { op: "sometime" } },
        { field: "start", date: { op: "overdue" } },
        { field: "title", contains: "  " },
        { field: "priority", is: ["urgent", "critical"] },
        "text",
        null,
        { field: "kind", is: ["project", "task"], extra: 1 },
      ],
    });
    expect(conditionsOf(parsed)).toEqual([
      { field: "priority", is: ["urgent"] },
      { field: "kind", is: ["task"] },
    ]);
  });

  it("drops a condition on a custom field that names nothing to compare with", () => {
    const parsed = parseFilterParam({
      v: 1,
      all: [
        { field: "custom", op: { type: "is_empty" } },
        { field: "custom", fieldId: "", op: { type: "is_empty" } },
        { field: "custom", fieldId: "f1" },
        { field: "custom", fieldId: "f1", op: { type: "sql", value: "x" } },
        { field: "custom", fieldId: "f1", op: { type: "text", op: "contains", value: "  " } },
        { field: "custom", fieldId: "f1", op: { type: "text", op: "matches", value: "a" } },
        { field: "custom", fieldId: "f1", op: { type: "number", op: "greater", value: null } },
        { field: "custom", fieldId: "f1", op: { type: "number", op: "greater", value: "3" } },
        { field: "custom", fieldId: "f1", op: { type: "number", op: "near", value: 3 } },
        { field: "custom", fieldId: "f1", op: { type: "date", date: { type: "before", date: "2026-02-30" } } },
        { field: "custom", fieldId: "f1", op: { type: "options", options: [] } },
        { field: "custom", fieldId: "f1", op: { type: "people", people: [3] } },
        { field: "custom", fieldId: "f1", op: { type: "checkbox", value: "yes" } },
        { field: "custom", fieldId: "f9", op: { type: "checkbox", value: true } },
      ],
    });
    expect(conditionsOf(parsed)).toEqual([
      { field: "custom", fieldId: "f9", op: { type: "checkbox", value: true } },
    ]);
  });

  it("keeps a condition on a field that no longer exists: the core matches nothing for it", () => {
    const condition: Condition = { field: "custom", fieldId: "gone", op: { type: "is_empty" } };
    expect(conditionsOf(parseFilterParam(through(toFilterParam([condition]))))).toEqual([condition]);
  });

  it("keeps a status or a person that no longer exists: the core matches nothing for it", () => {
    const param = { v: 1, all: [{ field: "status", is: ["gone"] }] };
    expect(conditionsOf(parseFilterParam(param))).toEqual([{ field: "status", is: ["gone"] }]);
  });

  it("reads a list of values once each, up to the core's list limit", () => {
    const many = Array.from({ length: 150 }, (_, index) => `s${index}`);
    const parsed = parseFilterParam({
      v: 1,
      all: [{ field: "status", is: [...many, "s0", "s1"] }],
    });
    expect((conditionsOf(parsed)[0] as { is: string[] }).is).toHaveLength(100);
  });

  it("keeps the conditions that fit the core's limits and drops the rest", () => {
    const all = Array.from({ length: 400 }, (_, index) => ({ field: "title", contains: `t${index}` }));
    const kept = conditionsOf(parseFilterParam({ v: 1, all }));
    expect(kept.length).toBeGreaterThan(0);
    expect(kept.length).toBeLessThan(MAX_FILTER_NODES);
    expect(kept[0]).toEqual({ field: "title", contains: "t0" });
  });
});

describe("the group parameter", () => {
  it("reads the keys the list can be grouped by", () => {
    for (const group of ["status", "assignee", "priority", "kind", "parent"]) {
      expect(parseGroup(group)).toBe(group);
    }
  });

  it("drops anything else", () => {
    expect(parseGroup("custom")).toBeUndefined();
    expect(parseGroup(3)).toBeUndefined();
    expect(parseGroup(undefined)).toBeUndefined();
  });
});
