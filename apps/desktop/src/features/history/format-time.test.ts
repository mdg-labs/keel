import { describe, expect, it } from "vitest";
import { formatRelative, formatTimestamp, isRepresentableTime } from "./format-time";

const NOW = 1_700_000_000_000;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const options = { locale: "en-US", timeZone: "UTC" };

describe("isRepresentableTime", () => {
  it("takes the times of a Date and no others", () => {
    expect(isRepresentableTime(NOW)).toBe(true);
    expect(isRepresentableTime(8.64e15)).toBe(true);
    expect(isRepresentableTime(-8.64e15)).toBe(true);
    expect(isRepresentableTime(8.64e15 + 1)).toBe(false);
    expect(isRepresentableTime(-8.64e15 - 1)).toBe(false);
    expect(isRepresentableTime(Number.NaN)).toBe(false);
  });
});

describe("formatRelative", () => {
  it("reads 'just now' under a minute, and for a time ahead of now", () => {
    expect(formatRelative(NOW, NOW)).toBe("just now");
    expect(formatRelative(NOW - 59_999, NOW)).toBe("just now");
    expect(formatRelative(NOW + 5 * MINUTE, NOW)).toBe("just now");
  });

  it("counts minutes, then hours, then days, rounding down", () => {
    expect(formatRelative(NOW - MINUTE, NOW)).toBe("1 min ago");
    expect(formatRelative(NOW - 59 * MINUTE - 59_000, NOW)).toBe("59 min ago");
    expect(formatRelative(NOW - HOUR, NOW)).toBe("1 h ago");
    expect(formatRelative(NOW - 2 * HOUR - 30 * MINUTE, NOW)).toBe("2 h ago");
    expect(formatRelative(NOW - 23 * HOUR - 59 * MINUTE, NOW)).toBe("23 h ago");
    expect(formatRelative(NOW - DAY, NOW)).toBe("1 day ago");
    expect(formatRelative(NOW - 3 * DAY - HOUR, NOW)).toBe("3 days ago");
    expect(formatRelative(NOW - 7 * DAY + 1, NOW)).toBe("6 days ago");
  });

  it("gives the date and time from a week on", () => {
    expect(formatRelative(NOW - 7 * DAY, NOW, options)).toBe(formatTimestamp(NOW - 7 * DAY, options));
    expect(formatRelative(NOW - 400 * DAY, NOW, options)).toBe(
      formatTimestamp(NOW - 400 * DAY, options),
    );
  });
});
