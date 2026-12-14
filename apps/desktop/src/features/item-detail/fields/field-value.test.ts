import { describe, expect, it } from "vitest";
import type { FieldDef_Serialize, FieldType, JsonValue } from "@/lib/bindings.gen";
import { isHttpUrl, isLocalDateValue, isOpenableUrl, readHeld } from "./field-value";

// Every table below states the result of the Rust function the TypeScript one mirrors. The cases
// come from the unit tests next to those functions (crates/keel-domain/src/fields/validate.rs,
// crates/keel-domain/src/time.rs) and from the values a client can meet.

describe("isHttpUrl, the read rule is_http_url of keel-domain", () => {
  it.each([
    // the cases `urls_are_absolute_http_or_https` accepts
    "http://example.com",
    "https://example.com/a/b?c=d#e",
    "HTTPS://Example.com",
    "https://user:pw@example.com:8080/x",
    "http://localhost:3000",
    "http://127.0.0.1/",
    "http://[::1]:8080/x",
    "https://example.com?q=1",
    // the write rule refuses these, the read rule does not
    "http://[not-ip]/x",
    "http://[not-ip]:80/",
    "http://[v1.fe80::a]/",
    "http://[fe80::1%25eth0]/",
    // no host syntax beyond a non-empty host and a numeric port in range
    "http://1.2.3.256/",
    "http://foo%20bar.com",
    "http://example.com:0080/",
    "http://example.com:65535",
    "http://:80@example.com",
    "http://a@b@example.com",
    "http://exa﻿mple.com",
  ])("reads %j as an address", (text) => {
    expect(isHttpUrl(text)).toBe(true);
  });

  it.each([
    // the cases `urls_are_absolute_http_or_https` refuses
    "",
    "example.com",
    "www.example.com/a",
    "/relative/path",
    "//example.com/x",
    "./a",
    "ftp://example.com",
    "javascript:alert(1)",
    "mailto:a@example.com",
    "file:///etc/hosts",
    "http://",
    "https:///path",
    "http://:80/",
    "http://example.com:/",
    "http://example.com:99999/",
    "http://example.com:80a/",
    "http://exa mple.com",
    "http://example.com/a b",
    " http://example.com",
    "http://example.com\n",
    "http://[::1/",
    "http://[::1]x/",
    // an empty bracketed host, a colon with no port, a scheme without the slashes
    "http://[]/",
    "http:example.com",
    "http://example.com:65536",
    "http://user@:80",
    // whitespace and control characters of Rust's `is_whitespace` and `is_control`
    "http://example.com/ ",
    "http://example.com/ ",
    "http://example.com/　",
    "http://example.com/\u0085",
    "http://example.com/\u007f",
    "http://example.com/\u009f",
    "http://example.com/\u0000",
  ])("does not read %j as an address", (text) => {
    expect(isHttpUrl(text)).toBe(false);
  });
});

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
    "http://example.com:",
    "",
  ])("does not open %j", (text) => {
    expect(isOpenableUrl(text)).toBe(false);
  });
});

describe("isLocalDateValue, LocalDate::from_str of keel-domain", () => {
  it.each([
    "2026-01-05",
    "2024-02-29",
    "2000-02-29",
    "0001-01-01",
    "0050-06-15",
    "0099-12-31",
    "0100-01-01",
    "9999-12-31",
  ])("reads %j", (text) => {
    expect(isLocalDateValue(text)).toBe(true);
  });

  it.each([
    "2026-02-30",
    "2026-1-5",
    "2026-01-05T10:00:00Z",
    "2026-13-01",
    "2026-00-10",
    "2026-01-00",
    "2026-01-32",
    "2025-02-29",
    "1900-02-29",
    "2100-02-29",
    "0000-01-01",
    "+026-01-05",
    "2026/01/05",
    "20260105",
    "２０２６-01-05",
    "2026-04-31",
    "",
  ])("does not read %j", (text) => {
    expect(isLocalDateValue(text)).toBe(false);
  });
});

const uuid = (n: number) => `018f0000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const OPTION_A = uuid(1);
const OPTION_B = uuid(2);
const GONE = uuid(3);
const PERSON = uuid(0xa1);

function definition(type: FieldType): FieldDef_Serialize {
  const deleted = { deleted_at: 0, deleted_by: PERSON };
  return {
    id: uuid(0xf0),
    name: "Field",
    field_type: type,
    options:
      type === "single_select" || type === "multi_select"
        ? [
            { id: OPTION_A, name: "A", rank: "1", tombstone: null },
            { id: OPTION_B, name: "B", rank: "2", tombstone: null },
            { id: GONE, name: "Gone", rank: "3", tombstone: deleted },
          ]
        : [],
    required: false,
    audit: { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON },
    tombstone: null,
  };
}

const stored = (type: string, value: JsonValue) => ({ type, value });

describe("readHeld, read_value of keel-domain", () => {
  const read = (type: FieldType, raw: JsonValue | undefined) => readHeld(definition(type), raw).kind;

  it("reads nothing, and null, as empty", () => {
    expect(read("text", undefined)).toBe("empty");
    expect(read("text", null)).toBe("empty");
  });

  it.each<[FieldType, JsonValue]>([
    ["text", stored("text", "")],
    ["text", stored("text", "hello")],
    ["number", stored("number", 0)],
    ["number", stored("number", -1.5)],
    ["checkbox", stored("checkbox", false)],
    ["date", stored("date", "0050-06-15")],
    ["url", stored("url", "http://1.2.3.256/")],
    ["url", stored("url", "HTTPS://example.com")],
    ["single_select", stored("single_select", OPTION_A)],
    ["single_select", stored("single_select", GONE)],
    ["multi_select", stored("multi_select", [])],
    ["multi_select", stored("multi_select", [OPTION_B, OPTION_A, GONE])],
    ["person", stored("person", PERSON)],
  ])("reads %s %j as a value", (type, raw) => {
    expect(read(type, raw)).toBe("value");
  });

  it.each<[FieldType, JsonValue]>([
    ["text", "just text"],
    ["text", ["text", "x"]],
    ["text", stored("text", null)],
    ["text", stored("text", 5)],
    ["text", { type: "text", value: "x", extra: 1 }],
    ["text", { type: "text" }],
    ["text", { type: "number", value: "x" }],
    ["number", stored("text", "about ten")],
    ["number", stored("number", "10")],
    ["checkbox", stored("checkbox", "true")],
    ["date", stored("date", "2026-02-30")],
    ["date", stored("date", "2026-01-05T10:00:00Z")],
    ["url", stored("url", "http://example.com:")],
    ["url", stored("url", "http:example.com")],
    ["url", stored("url", "javascript:alert(1)")],
    ["single_select", stored("single_select", uuid(0x99))],
    ["single_select", stored("single_select", "not-an-id")],
    ["single_select", stored("single_select", OPTION_A.toUpperCase())],
    ["single_select", stored("single_select", OPTION_A.replaceAll("-", ""))],
    ["single_select", stored("single_select", "018f0000-0000-4000-8000-000000000001")],
    ["multi_select", stored("multi_select", [OPTION_A, OPTION_A])],
    ["multi_select", stored("multi_select", [OPTION_A, uuid(0x99)])],
    ["multi_select", stored("multi_select", OPTION_A)],
    ["person", stored("person", "u1")],
    ["person", stored("person", 5)],
  ])("reads %s %j as unreadable", (type, raw) => {
    expect(read(type, raw)).toBe("unreadable");
  });

  it("reads a value stored as another type than the field's as unreadable, both ways", () => {
    expect(read("single_select", stored("person", OPTION_A))).toBe("unreadable");
    expect(read("person", stored("single_select", PERSON))).toBe("unreadable");
    expect(read("url", stored("text", "http://example.com"))).toBe("unreadable");
  });

  it("returns the payload of a readable value", () => {
    expect(readHeld(definition("number"), stored("number", 7))).toEqual({ kind: "value", value: 7 });
  });
});
