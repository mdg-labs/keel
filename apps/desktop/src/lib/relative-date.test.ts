import { describe, expect, it } from "vitest";
import { daysFrom, formatAbsoluteDate, formatRelativeDate } from "./relative-date";

const at = (date: string, today: string) => formatRelativeDate(date, today, "en-US");

describe("formatRelativeDate", () => {
  it("names today, tomorrow and yesterday", () => {
    expect(at("2026-12-18", "2026-12-18")).toBe("Today");
    expect(at("2026-12-19", "2026-12-18")).toBe("Tomorrow");
    expect(at("2026-12-17", "2026-12-18")).toBe("Yesterday");
  });

  it("counts days within seven either way", () => {
    expect(at("2026-12-24", "2026-12-18")).toBe("in 6 days");
    expect(at("2026-12-25", "2026-12-18")).toBe("in 7 days");
    expect(at("2026-12-12", "2026-12-18")).toBe("6 days ago");
    expect(at("2026-12-11", "2026-12-18")).toBe("7 days ago");
  });

  it("writes the absolute date beyond seven days", () => {
    expect(at("2026-12-26", "2026-12-18")).toBe("Dec 26, 2026");
    expect(at("2026-12-10", "2026-12-18")).toBe("Dec 10, 2026");
  });

  it("counts across a year boundary", () => {
    expect(at("2027-01-01", "2026-12-30")).toBe("in 2 days");
    expect(at("2026-12-30", "2027-01-02")).toBe("3 days ago");
    expect(at("2027-01-01", "2026-12-18")).toBe("Jan 1, 2027");
  });

  it("counts across a leap day", () => {
    expect(at("2028-03-01", "2028-02-28")).toBe("in 2 days");
    expect(at("2027-03-01", "2027-02-28")).toBe("Tomorrow");
  });

  it("keeps the years 0001 to 0099 as they are", () => {
    expect(daysFrom("0099-12-31", "0100-01-01")).toBe(1);
    expect(at("0001-01-02", "0001-01-01")).toBe("Tomorrow");
    expect(at("0004-03-01", "0004-02-28")).toBe("in 2 days");
    expect(at("0050-03-01", "0050-02-28")).toBe("Tomorrow");
    expect(at("0001-01-19", "0001-01-20")).toBe("Yesterday");
    expect(at("0001-01-01", "0001-01-20")).toBe(formatAbsoluteDate("0001-01-01", "en-US"));
  });

  it("shows text that is not a date as it is", () => {
    expect(at("soon", "2026-12-18")).toBe("soon");
    expect(at("2026-02-30", "2026-12-18")).toBe("2026-02-30");
    expect(at("2026-12-18", "never")).toBe("Dec 18, 2026");
  });
});

describe("formatAbsoluteDate", () => {
  it("is the calendar day in any time zone", () => {
    expect(formatAbsoluteDate("2026-03-10", "en-US")).toBe("Mar 10, 2026");
    expect(formatAbsoluteDate("not a date")).toBe("not a date");
  });
});
