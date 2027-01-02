import { describe, expect, it } from "vitest";
import type { JsonValue } from "@/lib/bindings.gen";
import { heldOf, isOpenableUrl, splitAddress } from "./field-value";

// What a stored value is readable as is the core's to say (`unreadable_fields` of the item, tested
// in crates/keel-core/tests/item_field_reads.rs); these tables cover what the app does with that
// answer, and the one rule that stays here, which addresses the opener capability lets through.

describe("isOpenableUrl, what the opener capability's case-sensitive scope lets through", () => {
  it.each(["http://example.com", "https://example.com/a?b#c", "http://1.2.3.256/", "http://[not-ip]/"])(
    "opens %j",
    (text) => {
      expect(isOpenableUrl(text)).toBe(true);
    },
  );

  it.each([
    "HTTPS://example.com",
    "Http://example.com",
    "HTTP://EXAMPLE.COM",
    "ftp://example.com",
    "http:example.com",
    "",
    "https://exa mple.com",
    'http://x" --flag "y',
    "https://example.com/a\tb",
    "https://example.com/\nb",
    "https://example.com/\u0000",
    "https://example.com/\u007f",
    "https://example.com/\u0085",
    "https://example.com/\u00a0b",
    "https://example.com/\u2028",
    "http://",
    "https://",
    "https:///path",
    "http://?q",
    "http://#f",
  ])(
    "does not open %j",
    (text) => {
      expect(isOpenableUrl(text)).toBe(false);
    },
  );
});

describe("heldOf, what an item holds for a field given the core's answer", () => {
  it("reads nothing, and null, as empty", () => {
    expect(heldOf(undefined, false)).toEqual({ kind: "empty" });
    expect(heldOf(null, false)).toEqual({ kind: "empty" });
  });

  it.each<[JsonValue]>([
    [{ type: "text", value: "hello" }],
    [{ type: "number", value: 0 }],
    [{ type: "checkbox", value: false }],
    [{ type: "multi_select", value: [] }],
  ])("opens the payload of the stored form %j", (stored) => {
    expect(heldOf(stored, false)).toEqual({
      kind: "value",
      value: (stored as { value: JsonValue }).value,
    });
  });

  it.each<[JsonValue]>([
    [{ type: "text", value: "x" }],
    ["just text"],
    [{ type: "number", value: 5 }],
  ])("is unreadable whatever is stored when the core says so: %j", (stored) => {
    expect(heldOf(stored, true)).toEqual({ kind: "unreadable" });
  });
});

describe("splitAddress", () => {
  it.each([
    ["https://example.com", ["example.com", "", ""]],
    ["https://example.com/spec", ["example.com", "", "/spec"]],
    ["http://example.com/spec", ["http://example.com", "", "/spec"]],
    ["HTTPS://example.com/spec", ["HTTPS://example.com", "", "/spec"]],
    ["https://example.com/a/long/path/to/the-page.html", ["example.com", "/a/long/path/to/the-p", "age.html"]],
    ["https://example.com?query=1", ["example.com", "", "?query=1"]],
    ["https://evil.example\\@example.com", ["evil.example", "\\@exa", "mple.com"]],
    ["https://\\evil.example/spec", ["\\evil.example", "", "/spec"]],
    ["https://example.com/a/ends/in/\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}", ["example.com", "/a/ends/in/\u{1F600}\u{1F600}", "\u{1F600}".repeat(8)]],
  ])("splits %j", (address, parts) => {
    expect(splitAddress(address)).toEqual(parts);
  });
});
