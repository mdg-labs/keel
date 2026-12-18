import { describe, expect, it } from "vitest";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import {
  addMonths,
  daysBetween,
  fitWeek,
  firstDayOfWeek,
  itemsOn,
  layoutWeek,
  monthEnd,
  monthStart,
  moveFrom,
  type Placed,
  placeItems,
  rangeLabel,
  rangeOf,
  spanOf,
  stepAnchor,
  weekdayOf,
  weekEnd,
  weekendDays,
  weekStart,
} from "./calendar-days";

function row(id: string, start: string | null, due: string | null): ItemRow_Serialize {
  return { node: { id, start_date: start, due_date: due } } as unknown as ItemRow_Serialize;
}

const placed = (...rows: ItemRow_Serialize[]): Placed[] =>
  rows.flatMap((item) => {
    const span = spanOf(item.node);
    return span ? [{ row: item, span }] : [];
  });

describe("the week of a locale", () => {
  it("starts on Sunday in the US and on Monday in Germany, and on Monday when the locale is unknown", () => {
    expect(firstDayOfWeek("en-US")).toBe(0);
    expect(firstDayOfWeek("de-DE")).toBe(1);
    expect(firstDayOfWeek("not a locale")).toBe(1);
  });

  it("ends on the weekend of the locale, Saturday and Sunday when the locale is unknown", () => {
    expect([...weekendDays("en-US")].sort()).toEqual([0, 6]);
    expect([...weekendDays("not a locale")].sort()).toEqual([0, 6]);
  });

  it("finds the weekday and the edges of a week", () => {
    expect(weekdayOf("2026-12-16")).toBe(3);
    expect(weekStart("2026-12-16", 1)).toBe("2026-12-14");
    expect(weekEnd("2026-12-16", 1)).toBe("2026-12-20");
    expect(weekStart("2026-12-16", 0)).toBe("2026-12-13");
    expect(weekStart("2026-12-13", 1)).toBe("2026-12-07");
    expect(weekEnd("2026-12-13", 0)).toBe("2026-12-19");
  });
});

describe("months", () => {
  it("finds the first and last day, across a leap year", () => {
    expect(monthStart("2026-12-16")).toBe("2026-12-01");
    expect(monthEnd("2026-12-16")).toBe("2026-12-31");
    expect(monthEnd("2028-02-10")).toBe("2028-02-29");
    expect(monthEnd("2027-02-10")).toBe("2027-02-28");
  });

  it("adds months on the same day, or the last day of a shorter month, across years", () => {
    expect(addMonths("2026-12-16", 1)).toBe("2027-01-16");
    expect(addMonths("2026-01-31", 1)).toBe("2026-02-28");
    expect(addMonths("2026-03-31", -1)).toBe("2026-02-28");
    expect(addMonths("2026-01-15", -2)).toBe("2025-11-15");
    expect(addMonths("2026-01-15", 25)).toBe("2028-02-15");
  });

  it("steps by a month in the month layout and by a week in the week layout", () => {
    expect(stepAnchor("month", "2026-12-16", 1)).toBe("2027-01-16");
    expect(stepAnchor("week", "2026-12-16", -1)).toBe("2026-12-09");
  });
});

describe("the days of the years 0001 to 0099", () => {
  // The weekday of an ISO date, which reads the year as written, as the one to compare with.
  const weekdayByDate = (day: string) => new Date(`${day}T00:00:00Z`).getUTCDay();

  it("keeps the year across 31 December 0099 and 1 January 0100", () => {
    expect(weekdayOf("0099-12-31")).toBe(weekdayByDate("0099-12-31"));
    expect(weekdayOf("0100-01-01")).toBe(weekdayByDate("0100-01-01"));
    expect(weekdayOf("0100-01-01")).toBe((weekdayOf("0099-12-31") + 1) % 7);
    expect(daysBetween("0099-12-31", "0100-01-01")).toBe(1);
    // Years 1 to 99 hold 24 leap years: 4, 8 and so on to 96.
    expect(daysBetween("0001-01-01", "0100-01-01")).toBe(99 * 365 + 24);
  });

  it("finds the edges of a month and adds months across them", () => {
    expect(monthStart("0099-12-15")).toBe("0099-12-01");
    expect(monthEnd("0099-12-15")).toBe("0099-12-31");
    expect(monthEnd("0096-02-10")).toBe("0096-02-29");
    expect(monthEnd("0100-02-10")).toBe("0100-02-28");
    expect(addMonths("0099-12-31", 1)).toBe("0100-01-31");
    expect(addMonths("0100-01-31", 1)).toBe("0100-02-28");
    expect(addMonths("0100-01-15", -1)).toBe("0099-12-15");
    expect(addMonths("0001-01-31", 1)).toBe("0001-02-28");
    expect(stepAnchor("month", "0099-12-31", 1)).toBe("0100-01-31");
  });

  it("draws the weeks of a range that crosses the turn of the century, with no year of the twentieth", () => {
    const week = rangeOf("week", "0099-12-31", 1);
    expect(week.weeks).toHaveLength(1);
    expect(week.weeks[0]).toContain("0099-12-31");
    expect(week.from).toBe(weekStart("0099-12-31", 1));
    expect(weekdayOf(week.from)).toBe(1);
    expect(week.to).toBe(weekEnd("0099-12-31", 1));
    const month = rangeOf("month", "0099-12-15", 1);
    const days = month.weeks.flat();
    expect(days.every((day) => day.startsWith("0099-") || day.startsWith("0100-"))).toBe(true);
    expect(days.slice(1).map((day, at) => daysBetween(days[at] as string, day))).toEqual(days.slice(1).map(() => 1));
    expect(days).toContain("0099-12-01");
    expect(days).toContain("0099-12-31");
    expect(month.weeks.every((days) => weekdayOf(days[0] as string) === 1)).toBe(true);
  });

  it("names a month of the year 0099 and its days", () => {
    expect(rangeLabel("month", "0099-12-15", 1)).toContain("99");
    expect(rangeLabel("month", "0099-12-15", 1)).not.toContain("1999");
  });
});

describe("the range of a layout", () => {
  it("is whole weeks from the first week of the month to its last", () => {
    const range = rangeOf("month", "2026-12-16", 0);
    expect([range.from, range.to]).toEqual(["2026-11-29", "2027-01-02"]);
    expect(range.weeks).toHaveLength(5);
    expect(range.weeks.every((week) => week.length === 7)).toBe(true);
    expect(range.weeks[1]?.[0]).toBe("2026-12-06");
  });

  it("is six weeks for a month that begins late in the week, and four for a February that fills its weeks", () => {
    expect(rangeOf("month", "2026-08-10", 0).weeks).toHaveLength(6);
    expect(rangeOf("month", "2027-02-10", 1).weeks).toHaveLength(4);
  });

  it("is the one week around the day in the week layout", () => {
    const range = rangeOf("week", "2026-12-16", 1);
    expect(range.weeks).toEqual([
      ["2026-12-14", "2026-12-15", "2026-12-16", "2026-12-17", "2026-12-18", "2026-12-19", "2026-12-20"],
    ]);
    expect([range.from, range.to]).toEqual(["2026-12-14", "2026-12-20"]);
  });

  it("is named by the month, or by the days of the week with the months and years it crosses", () => {
    // The names of the months are the locale's: these tests run in whichever one the machine has.
    expect(rangeLabel("month", "2026-12-16", 1)).toMatch(/^\S+ 2026$|^2026 \S+$/);
    expect(rangeLabel("week", "2026-12-16", 1)).toMatch(/^14 to 20 \S+$/);
    expect(rangeLabel("week", "2026-12-30", 1)).toMatch(/^28 \S+ 2026 to 3 \S+ 2027$/);
    expect(rangeLabel("week", "2026-06-30", 1)).toMatch(/^29 \S+ to 5 \S+$/);
  });
});

describe("the days an item is on", () => {
  it("is the day of the one date it has, the days from its start to its due date, or none", () => {
    expect(spanOf({ start_date: null, due_date: "2026-12-10" })).toEqual({ from: "2026-12-10", to: "2026-12-10" });
    expect(spanOf({ start_date: "2026-12-03", due_date: null })).toEqual({ from: "2026-12-03", to: "2026-12-03" });
    expect(spanOf({ start_date: "2026-12-03", due_date: "2026-12-10" })).toEqual({ from: "2026-12-03", to: "2026-12-10" });
    expect(spanOf({ start_date: null, due_date: null })).toBeNull();
  });

  it("keeps the items that touch the range, a span that crosses it included, in the order they came", () => {
    const rows = [
      row("before", null, "2026-11-28"),
      row("single", "2026-12-02", null),
      row("none", null, null),
      row("across", "2026-11-01", "2027-02-01"),
      row("edge", "2027-01-02", "2027-01-10"),
      row("after", "2027-01-03", null),
    ];
    expect(placeItems(rows, "2026-11-29", "2027-01-02").map(({ row: item }) => item.node.id)).toEqual([
      "single",
      "across",
      "edge",
    ]);
  });

  it("lists the items on a day, the earlier start first and the longer span before the shorter", () => {
    const items = placed(
      row("late", "2026-12-05", "2026-12-06"),
      row("short", "2026-12-03", "2026-12-05"),
      row("long", "2026-12-03", "2026-12-09"),
      row("off", "2026-12-06", "2026-12-07"),
    );
    expect(itemsOn(items, "2026-12-05").map(({ row: item }) => item.node.id)).toEqual(["long", "short", "late"]);
  });
});

describe("laying out a week", () => {
  const week = rangeOf("week", "2026-12-16", 0).weeks[0] as string[];

  it("puts a bar on the columns of its days and cuts it at the ends of the week", () => {
    const segments = layoutWeek(week, placed(row("bar", "2026-12-10", "2026-12-15"), row("long", "2026-12-01", "2026-12-31")));
    const bar = segments.find((segment) => segment.placed.row.node.id === "bar");
    expect(bar).toMatchObject({ column: 0, length: 3, continuesBefore: true, continuesAfter: false });
    const long = segments.find((segment) => segment.placed.row.node.id === "long");
    expect(long).toMatchObject({ column: 0, length: 7, continuesBefore: true, continuesAfter: true });
  });

  it("puts what overlaps on different lines, and reuses a line where the days are free", () => {
    const segments = layoutWeek(
      week,
      placed(
        row("a", "2026-12-13", "2026-12-15"),
        row("b", "2026-12-14", "2026-12-16"),
        row("c", "2026-12-16", "2026-12-17"),
        row("d", "2026-12-18", null),
      ),
    );
    const lane = (id: string) => segments.find((segment) => segment.placed.row.node.id === id)?.lane;
    expect([lane("a"), lane("b"), lane("c"), lane("d")]).toEqual([0, 1, 0, 0]);
  });

  it("leaves out an item that is not in the week", () => {
    expect(layoutWeek(week, placed(row("x", "2026-12-20", "2026-12-21")))).toEqual([]);
  });
});

describe("fitting a week into the lines a cell has room for", () => {
  const week = rangeOf("week", "2026-12-16", 0).weeks[0] as string[];

  it("keeps everything that fits and has no more", () => {
    const segments = layoutWeek(week, placed(row("a", "2026-12-14", null), row("b", "2026-12-14", null)));
    const fit = fitWeek(segments, 2);
    expect(fit.visible).toHaveLength(2);
    expect(fit.more.every((hidden) => hidden.length === 0)).toBe(true);
  });

  it("gives the last line of a day with too many to +N more, and leaves out the items on it and below", () => {
    const segments = layoutWeek(
      week,
      placed(
        row("a", "2026-12-14", null),
        row("b", "2026-12-14", null),
        row("c", "2026-12-14", null),
        row("d", "2026-12-14", null),
        row("e", "2026-12-15", null),
      ),
    );
    const fit = fitWeek(segments, 3);
    expect(fit.visible.map((segment) => segment.placed.row.node.id)).toEqual(["a", "b", "e"]);
    expect(fit.more[1]?.map((segment) => segment.placed.row.node.id)).toEqual(["c", "d"]);
    expect(fit.more[2]).toEqual([]);
  });

  it("shows +N more on every day of a bar that was left out, and takes the line from what it would cover", () => {
    const segments = layoutWeek(
      week,
      placed(
        row("a", "2026-12-14", "2026-12-16"),
        row("b", "2026-12-14", "2026-12-16"),
        row("c", "2026-12-14", "2026-12-16"),
        row("x", "2026-12-15", null),
        row("y", "2026-12-16", null),
      ),
    );
    const fit = fitWeek(segments, 2);
    const hidden = (day: number) => fit.more[day]?.map((segment) => segment.placed.row.node.id).sort();
    expect(fit.visible.every((segment) => segment.lane < 1)).toBe(true);
    for (const day of [1, 2, 3]) {
      expect(hidden(day)?.length).toBeGreaterThan(0);
      const shown = fit.visible.filter(
        (segment) => segment.column <= day && day < segment.column + segment.length,
      );
      expect(shown.length + 1).toBeLessThanOrEqual(2);
    }
  });

  it("always has one line", () => {
    const segments = layoutWeek(week, placed(row("a", "2026-12-14", null), row("b", "2026-12-14", null)));
    const fit = fitWeek(segments, 0);
    expect(fit.visible).toEqual([]);
    expect(fit.more[1]).toHaveLength(2);
  });
});

describe("moving between days", () => {
  it("moves by a day, a week, to the edges of the week and by a month or a week", () => {
    expect(moveFrom("previous-day", "2026-12-01", "month", 1)).toBe("2026-11-30");
    expect(moveFrom("next-day", "2026-12-31", "month", 1)).toBe("2027-01-01");
    expect(moveFrom("previous-week", "2026-12-03", "month", 1)).toBe("2026-11-26");
    expect(moveFrom("next-week", "2026-12-28", "month", 1)).toBe("2027-01-04");
    expect(moveFrom("week-start", "2026-12-16", "month", 1)).toBe("2026-12-14");
    expect(moveFrom("week-end", "2026-12-16", "month", 1)).toBe("2026-12-20");
    expect(moveFrom("week-start", "2026-12-16", "month", 0)).toBe("2026-12-13");
    expect(moveFrom("next-period", "2026-12-31", "month", 1)).toBe("2027-01-31");
    expect(moveFrom("previous-period", "2026-03-31", "month", 1)).toBe("2026-02-28");
    expect(moveFrom("next-period", "2026-12-16", "week", 1)).toBe("2026-12-23");
  });
});
