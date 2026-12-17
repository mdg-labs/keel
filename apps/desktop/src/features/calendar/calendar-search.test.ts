import { describe, expect, it } from "vitest";
import { calendarState, parseCalendarSearch, searchOfCalendar } from "./calendar-search";

describe("the search of the calendar", () => {
  it("keeps the week layout and a real day, and drops what is neither", () => {
    expect(parseCalendarSearch({ layout: "week", date: "2026-12-16" })).toMatchObject({
      layout: "week",
      date: "2026-12-16",
    });
    expect(parseCalendarSearch({ layout: "month", date: "2026-02-30" })).toMatchObject({
      layout: undefined,
      date: undefined,
    });
    expect(parseCalendarSearch({ layout: 3, date: 20261216 })).toMatchObject({
      layout: undefined,
      date: undefined,
    });
  });

  it("keeps what the list and the board keep: the filter, the open item and the open view", () => {
    const filter = { v: 1, all: [{ field: "status", is: ["a"] }] };
    const parsed = parseCalendarSearch({ item: "i1", view: "v1", filter });
    expect(parsed).toMatchObject({ item: "i1", view: "v1" });
    expect(parsed.filter).toBeDefined();
  });

  it("shows the month around today until the URL says otherwise", () => {
    expect(calendarState({}, "2026-12-16")).toEqual({ layout: "month", date: "2026-12-16" });
    expect(calendarState({ layout: "week", date: "2026-03-02" }, "2026-12-16")).toEqual({
      layout: "week",
      date: "2026-03-02",
    });
  });

  it("writes the month layout and today as no parameter", () => {
    expect(searchOfCalendar("month", null)).toEqual({ layout: undefined, date: undefined });
    expect(searchOfCalendar("week", "2026-12-23")).toEqual({ layout: "week", date: "2026-12-23" });
  });
});
