import { describe, expect, it } from "vitest";
import { formatLocalDate, parseLocalDate, toLocalDate } from "./date";
import { transitionAllowed } from "./status";

describe("transitionAllowed", () => {
  const transitions = [
    ["a", "b"],
    ["b", "c"],
  ] as const;

  it("allows every move when the workflow has no allow-list", () => {
    expect(transitionAllowed(null, "a", "c")).toBe(true);
  });

  it("allows exactly the listed moves, and staying where the item is", () => {
    expect(transitionAllowed(transitions, "a", "b")).toBe(true);
    expect(transitionAllowed(transitions, "a", "c")).toBe(false);
    expect(transitionAllowed(transitions, "b", "a")).toBe(false);
    expect(transitionAllowed(transitions, "c", "c")).toBe(true);
  });

  it("allows any status for an item that has none", () => {
    expect(transitionAllowed(transitions, null, "c")).toBe(true);
  });
});

describe("date-only values", () => {
  it("reads the calendar day a value names, in the local time zone", () => {
    const date = parseLocalDate("2026-03-10");
    expect([date?.getFullYear(), date?.getMonth(), date?.getDate()]).toEqual([2026, 2, 10]);
  });

  it("does not read a value that names no day", () => {
    expect(parseLocalDate("2026-02-30")).toBeNull();
    expect(parseLocalDate("2026-3-1")).toBeNull();
    expect(parseLocalDate("soon")).toBeNull();
  });

  it("writes the day a local date falls on", () => {
    expect(toLocalDate(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
    expect(toLocalDate(new Date(2026, 11, 31, 0, 0))).toBe("2026-12-31");
  });

  it("shows the day it names, whatever the time zone", () => {
    expect(formatLocalDate("2026-03-10")).toMatch(/10/);
    expect(formatLocalDate("not a date")).toBe("not a date");
  });
});
