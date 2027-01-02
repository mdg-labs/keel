import { describe, expect, it } from "vitest";
import { fitsToParse, isCrlfOnly, normalizeBreaks, sourceOffset, withoutDirectionControls } from "./text";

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

describe("where a rendered character is written", () => {
  it("is told for a text that the source holds once", () => {
    expect(sourceOffset("**bold** text", "bold", 2)).toBe(4);
    expect(sourceOffset("a & b", "a & b", 3)).toBe(3);
    expect(sourceOffset("&amp; then more", " then more", 1)).toBe(6);
    expect(sourceOffset("more &amp;", "more ", 5)).toBe(5);
    expect(sourceOffset("one one", "one", 1)).toBeUndefined();
    expect(sourceOffset("one", "two", 1)).toBeUndefined();
  });

  it.each([
    ["&amp;", "&"],
    ["&#38;", "&"],
    ["&#x26;", "&"],
    ["&#X3C;", "&"],
    ["Tom &frac34; full", "Tom &"],
  ])("is not told inside the character reference of %s", (source, part) => {
    expect(sourceOffset(source, part, part.length)).toBeUndefined();
  });
});

describe("what the parser is given", () => {
  const table = (columns: number, rows: number) =>
    `${"|a".repeat(columns)}|\n${"|-".repeat(columns)}|\n${"|\n".repeat(rows)}`;

  it("takes a long text of ordinary prose, lists, tables and quotes", () => {
    const part = "## Part\n\nThe **panel** keeps its _draft_.\n\n- one\n- [ ] two\n\n> said\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n";
    expect(fitsToParse(part.repeat(130))).toBe(true);
  });

  it("counts the cells a table is filled up to, over every table", () => {
    expect(fitsToParse(table(100, 100))).toBe(true);
    expect(fitsToParse(table(500, 500))).toBe(false);
    expect(fitsToParse(table(1000, 1000))).toBe(false);
    expect(fitsToParse(`${table(100, 100)}\n`.repeat(2))).toBe(false);
    expect(fitsToParse(table(500, 500).replaceAll("\n", "\r\n"))).toBe(false);
    expect(fitsToParse(table(500, 500).replaceAll("\n", "\r"))).toBe(false);
  });

  it.each([
    ["emphasis nested in each other", `${"*a ".repeat(1500)}${"b* ".repeat(1500)}`],
    ["a long quote with fences and lazy lines", "> ```\n> a\nb\n".repeat(1000)],
    ["lists nested far on one line", `${"- ".repeat(60)}a`],
    ["quotes nested far", `${">".repeat(50)} a`],
    ["more than 15,000 characters", "a".repeat(15_001)],
    ["lines that continue 40 lists", `${"- ".repeat(40)}a\n${"b\n".repeat(49_000)}`],
    ["lines that continue 10 lists", `${"* ".repeat(10)}a\n${"b\n".repeat(8_000)}`],
  ])("does not take %s", (_name, source) => {
    expect(fitsToParse(source)).toBe(false);
  });

  it("takes a text of 15,000 characters", () => {
    expect(fitsToParse("a".repeat(15_000))).toBe(true);
  });
});

describe("direction", () => {
  it("takes out every character that sets a direction and writes a space for every separator", () => {
    const controls = "\u061C\u200E\u200F\u202A\u202B\u202C\u202D\u202E\u2066\u2067\u2068\u2069";
    expect(withoutDirectionControls(`a${controls}b`)).toBe("ab");
    expect(withoutDirectionControls("a\u001Cb\u001Dc\u001Ed\u0085e\u2028f\u2029g")).toBe("a b c d e f g");
    expect(withoutDirectionControls("a \u05D0\u200B\u00AD\nb\t")).toBe("a \u05D0\u200B\u00AD\nb\t");
  });
});
