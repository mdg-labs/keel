import { describe, expect, it } from "vitest";
import { parseGanttSearch, scaleOf, searchOfScale } from "./gantt-search";

describe("the search of the Gantt route", () => {
  it("reads the scale, and takes the week for anything it does not know", () => {
    expect(parseGanttSearch({ scale: "day" }).scale).toBe("day");
    expect(parseGanttSearch({ scale: "month" }).scale).toBe("month");
    expect(parseGanttSearch({ scale: "week" }).scale).toBeUndefined();
    expect(parseGanttSearch({ scale: "year" }).scale).toBeUndefined();
    expect(parseGanttSearch({ scale: 3 }).scale).toBeUndefined();
    expect(scaleOf(parseGanttSearch({}))).toBe("week");
    expect(scaleOf(parseGanttSearch({ scale: "day" }))).toBe("day");
  });

  it("keeps what the other pages keep: the filter, the open item and the open view", () => {
    expect(parseGanttSearch({ item: "i1", view: "v1", scale: "day" })).toMatchObject({ item: "i1", view: "v1", scale: "day" });
  });

  it("leaves the scale out for the week", () => {
    expect(searchOfScale("week")).toEqual({ scale: undefined });
    expect(searchOfScale("day")).toEqual({ scale: "day" });
    expect(searchOfScale("month")).toEqual({ scale: "month" });
  });
});
