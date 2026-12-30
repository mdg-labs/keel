import { describe, expect, it } from "vitest";
import { isCrlfOnly, normalizeBreaks } from "./text";

describe("line endings", () => {
  it("tells a text whose every break is CRLF from the others", () => {
    expect(isCrlfOnly("a\r\nb\r\n")).toBe(true);
    expect(isCrlfOnly("a\nb\n")).toBe(false);
    expect(isCrlfOnly("a\r\nb\n")).toBe(false);
    expect(isCrlfOnly("a\r\nb\rc")).toBe(false);
    expect(isCrlfOnly("no break")).toBe(false);
    expect(isCrlfOnly("")).toBe(false);
  });

  it("writes every break as LF", () => {
    expect(normalizeBreaks("a\r\nb\rc\nd")).toBe("a\nb\nc\nd");
  });
});
