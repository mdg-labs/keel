import { describe, expect, it } from "vitest";
import type { Filter_Deserialize } from "@/lib/bindings.gen";
import {
  CALENDAR_RESERVE,
  datedFilter,
  overlapFilter,
} from "@/features/calendar/use-calendar-items";
import {
  addDays,
  canAdd,
  type Condition,
  conditionFilter,
  countNodes,
  depthOf,
  fitsLimits,
  isLocalDate,
  itemsFilter,
  localToday,
  MAX_FILTER_DEPTH,
  MAX_FILTER_NODES,
  withinLimits,
} from "./ast";

const TODAY = "2026-12-13";

const predicate = (value: object) => ({ type: "predicate", value });

describe("the filter of one condition", () => {
  it("builds a status predicate", () => {
    expect(conditionFilter({ field: "status", is: ["s1", "s2"] }, TODAY)).toEqual(
      predicate({ type: "status", statuses: ["s1", "s2"] }),
    );
  });

  it("builds a status category predicate", () => {
    expect(conditionFilter({ field: "category", is: ["todo", "in_progress"] }, TODAY)).toEqual(
      predicate({ type: "status_category", categories: ["todo", "in_progress"] }),
    );
  });

  it("builds a kind predicate", () => {
    expect(conditionFilter({ field: "kind", is: ["epic"] }, TODAY)).toEqual(
      predicate({ type: "kind", kinds: ["epic"] }),
    );
  });

  it("builds an assignee predicate, an unassigned one, and an or of both", () => {
    expect(conditionFilter({ field: "assignee", is: ["u1"] }, TODAY)).toEqual(
      predicate({ type: "assignee", people: ["u1"] }),
    );
    expect(conditionFilter({ field: "assignee", is: [], unassigned: true }, TODAY)).toEqual(
      predicate({ type: "unassigned" }),
    );
    expect(conditionFilter({ field: "assignee", is: ["u1"], unassigned: true }, TODAY)).toEqual({
      type: "or",
      value: [predicate({ type: "assignee", people: ["u1"] }), predicate({ type: "unassigned" })],
    });
  });

  it("builds a priority predicate, a no-priority one, and an or of both", () => {
    expect(conditionFilter({ field: "priority", is: ["high"] }, TODAY)).toEqual(
      predicate({ type: "priority", priorities: ["high"] }),
    );
    expect(conditionFilter({ field: "priority", is: [], none: true }, TODAY)).toEqual(
      predicate({ type: "no_priority" }),
    );
    expect(conditionFilter({ field: "priority", is: ["low"], none: true }, TODAY)).toEqual({
      type: "or",
      value: [predicate({ type: "priority", priorities: ["low"] }), predicate({ type: "no_priority" })],
    });
  });

  it("builds the before, after, between and empty forms of a start and a due date", () => {
    expect(
      conditionFilter({ field: "due", date: { op: "before", date: "2026-05-01" } }, TODAY),
    ).toEqual(predicate({ type: "due_date", date: { type: "before", date: "2026-05-01" } }));
    expect(
      conditionFilter({ field: "start", date: { op: "after", date: "2026-05-01" } }, TODAY),
    ).toEqual(predicate({ type: "start_date", date: { type: "after", date: "2026-05-01" } }));
    expect(
      conditionFilter(
        { field: "due", date: { op: "between", from: "2026-05-01", to: "2026-05-31" } },
        TODAY,
      ),
    ).toEqual(
      predicate({
        type: "due_date",
        date: { type: "between", from: "2026-05-01", to: "2026-05-31" },
      }),
    );
    expect(conditionFilter({ field: "start", date: { op: "empty" } }, TODAY)).toEqual(
      predicate({ type: "start_date", date: { type: "empty" } }),
    );
  });

  it("turns overdue into a due date strictly before today and a category that is not done", () => {
    expect(conditionFilter({ field: "due", date: { op: "overdue" } }, TODAY)).toEqual({
      type: "and",
      value: [
        predicate({ type: "due_date", date: { type: "before", date: TODAY } }),
        { type: "not", value: predicate({ type: "status_category", categories: ["done"] }) },
      ],
    });
  });

  it("turns the next 7 days into today and the six days after it, both included", () => {
    expect(conditionFilter({ field: "due", date: { op: "next7" } }, TODAY)).toEqual({
      type: "and",
      value: [
        predicate({ type: "due_date", date: { type: "between", from: TODAY, to: "2026-12-19" } }),
      ],
    });
    expect(conditionFilter({ field: "start", date: { op: "next7" } }, "2026-12-28")).toEqual({
      type: "and",
      value: [
        predicate({
          type: "start_date",
          date: { type: "between", from: "2026-12-28", to: "2027-01-03" },
        }),
      ],
    });
  });

  it("builds a title contains predicate from the trimmed text", () => {
    expect(conditionFilter({ field: "title", contains: "  login " }, TODAY)).toEqual(
      predicate({ type: "title", op: "contains", value: "login" }),
    );
  });

  it("wraps a negated condition in a not", () => {
    expect(conditionFilter({ not: true, field: "status", is: ["s1"] }, TODAY)).toEqual({
      type: "not",
      value: predicate({ type: "status", statuses: ["s1"] }),
    });
    expect(conditionFilter({ not: true, field: "due", date: { op: "overdue" } }, TODAY)).toMatchObject({
      type: "not",
      value: { type: "and" },
    });
  });

  it("builds nothing for a condition that names nothing", () => {
    expect(conditionFilter({ field: "status", is: [] }, TODAY)).toBeNull();
    expect(conditionFilter({ field: "assignee", is: [] }, TODAY)).toBeNull();
    expect(conditionFilter({ field: "priority", is: [] }, TODAY)).toBeNull();
    expect(conditionFilter({ field: "title", contains: "   " }, TODAY)).toBeNull();
  });
});

describe("the filter of a list or a board", () => {
  const base = [
    predicate({ type: "project", projects: ["p1"] }),
    predicate({ type: "kind", kinds: ["epic", "task", "subtask"] }),
  ];

  it("is the project and the kinds for the empty filter", () => {
    expect(itemsFilter("p1", [], TODAY)).toEqual({ type: "and", value: base });
  });

  it("puts the extras before the conditions, all in one and", () => {
    const conditions: Condition[] = [
      { field: "status", is: ["s1"] },
      { not: true, field: "title", contains: "x" },
    ];
    const extra = predicate({ type: "status", statuses: ["s9"] });
    expect(itemsFilter("p1", conditions, TODAY, [extra as never])).toEqual({
      type: "and",
      value: [
        ...base,
        extra,
        predicate({ type: "status", statuses: ["s1"] }),
        { type: "not", value: predicate({ type: "title", op: "contains", value: "x" }) },
      ],
    });
  });
});

describe("dates", () => {
  it("reads a real calendar day only", () => {
    expect(isLocalDate("2026-02-28")).toBe(true);
    expect(isLocalDate("2024-02-29")).toBe(true);
    expect(isLocalDate("2026-02-29")).toBe(false);
    expect(isLocalDate("0099-12-31")).toBe(true);
    expect(isLocalDate("0001-01-01")).toBe(true);
    expect(isLocalDate("0000-01-01")).toBe(false);
    expect(isLocalDate("2026-13-01")).toBe(false);
    expect(isLocalDate("26-1-1")).toBe(false);
    expect(isLocalDate(20261213)).toBe(false);
  });

  it("names today by the local calendar day", () => {
    expect(localToday(new Date(2026, 11, 3, 23, 59))).toBe("2026-12-03");
    expect(localToday(new Date(2026, 0, 1, 0, 0))).toBe("2026-01-01");
  });

  it("adds days across month and year ends", () => {
    expect(addDays("2026-12-31", 1)).toBe("2027-01-01");
    expect(addDays("2024-02-28", 2)).toBe("2024-03-01");
    expect(addDays("0099-12-31", 1)).toBe("0100-01-01");
    expect(addDays("0100-01-01", -1)).toBe("0099-12-31");
    expect(addDays("0001-01-01", 30)).toBe("0001-01-31");
  });
});

describe("the limits of the core", () => {
  const title = (index: number): Condition => ({ field: "title", contains: `t${index}` });

  it("counts the nodes and the depth of a filter", () => {
    const filter = itemsFilter("p1", [{ not: true, field: "due", date: { op: "overdue" } }], TODAY);
    // and, project, kind, not, and, due date, not, category
    expect(countNodes(filter)).toBe(8);
    expect(depthOf(filter)).toBe(5);
  });

  it("stays within the limits for the costliest condition however it is negated", () => {
    expect(fitsLimits([{ not: true, field: "due", date: { op: "overdue" } }])).toBe(true);
  });

  it("stops offering conditions before the merged filter would pass the node limit", () => {
    const fits = withinLimits(Array.from({ length: 400 }, (_, index) => title(index)));
    expect(fits.length).toBeLessThan(400);
    expect(canAdd(fits)).toBe(false);
    expect(canAdd(fits.slice(0, -10))).toBe(true);
    // The merged filter of what fits, with a group or column predicate on top, is within the limit.
    const merged = itemsFilter("p1", fits, TODAY, [predicate({ type: "unassigned" }) as never]);
    expect(countNodes(merged)).toBeLessThanOrEqual(MAX_FILTER_NODES);
    expect(depthOf(merged)).toBeLessThanOrEqual(MAX_FILTER_DEPTH);
  });

  it("leaves room for what every view but the calendar adds, at the limit of the node count", () => {
    const fits = withinLimits(Array.from({ length: 400 }, (_, index) => title(index)));
    const extras: Filter_Deserialize[][] = [
      [datedFilter()],
      [{ type: "not", value: { type: "predicate", value: { type: "unassigned" } } }],
    ];
    for (const added of extras) {
      const merged = itemsFilter("p1", fits, TODAY, added);
      expect(countNodes(merged)).toBeLessThanOrEqual(MAX_FILTER_NODES);
      expect(depthOf(merged)).toBeLessThanOrEqual(MAX_FILTER_DEPTH);
    }
    // The conditions that fit are the most there is room for: with the Gantt chart's dated filter
    // added, the merged filter has exactly as many nodes as the core allows.
    expect(countNodes(itemsFilter("p1", fits, TODAY, [datedFilter()]))).toBe(MAX_FILTER_NODES);
    expect(fitsLimits([...fits, title(fits.length)])).toBe(false);
  });

  it("keeps more conditions than the calendar has room for, and reserves the calendar's overlap only on request", () => {
    const many = Array.from({ length: 400 }, (_, index) => title(index));
    const forViews = withinLimits(many);
    const forCalendar = withinLimits(many, CALENDAR_RESERVE);
    expect(forCalendar.length).toBeLessThan(forViews.length);
    expect(fitsLimits(forViews, CALENDAR_RESERVE)).toBe(false);
    expect(fitsLimits(forCalendar, CALENDAR_RESERVE)).toBe(true);
    expect(canAdd(forCalendar.slice(0, -10), CALENDAR_RESERVE)).toBe(true);
    expect(canAdd(forCalendar, CALENDAR_RESERVE)).toBe(false);
    // The calendar's reserve is as big as the overlap of any range, and leaves exactly the core's limit.
    expect(countNodes(itemsFilter("p1", forCalendar, TODAY, [overlapFilter("2026-12-01", "2026-12-31")]))).toBe(
      MAX_FILTER_NODES,
    );
    expect(countNodes(itemsFilter("p1", [], TODAY, CALENDAR_RESERVE))).toBe(
      countNodes(itemsFilter("p1", [], TODAY, [overlapFilter("2026-12-01", "2026-12-31")])),
    );
  });
});
