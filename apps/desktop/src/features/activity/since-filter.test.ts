import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sinceTimestamp } from "./since-filter";

// Santiago, Chile moved its clocks forward at midnight on 2026-09-06: that day has no 00:00, its
// first moment is 01:00.
const ZONE = "America/Santiago";

describe("sinceTimestamp in a zone whose clock skips midnight", () => {
  beforeEach(() => {
    vi.stubEnv("TZ", ZONE);
  });

  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("runs in the zone, where 2026-09-06 has no midnight", () => {
    // Without this the tests below could pass in the machine's own zone.
    expect(new Date(2026, 8, 6, 0, 0, 0, 0).getHours()).toBe(1);
    expect(new Date(2026, 8, 5, 23, 59).getTimezoneOffset()).not.toBe(new Date(2026, 8, 6, 12).getTimezoneOffset());
  });

  it("starts a period at the first moment of its first day", () => {
    const noon = new Date(2026, 8, 6, 12).getTime();
    const since = sinceTimestamp("week", noon);
    expect(since).toBe(new Date(2026, 7, 31, 0, 0, 0, 0).getTime());
    const start = new Date(since as number);
    expect([start.getMonth(), start.getDate(), start.getHours(), start.getMinutes()]).toEqual([7, 31, 0, 0]);
  });

  it("starts today at the first moment of today, which here is 01:00", () => {
    const noon = new Date(2026, 8, 6, 12).getTime();
    expect(sinceTimestamp("today", noon)).toBe(new Date(2026, 8, 6, 1).getTime());
  });
});
