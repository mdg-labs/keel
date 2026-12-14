import { useState } from "react";
import type { FieldDef_Serialize, JsonValue } from "@/lib/bindings.gen";

/** What an item holds for a field, read against the field's current definition. */
export type Held =
  | { kind: "empty" }
  /** Something is stored that is not a value of the field's current type. */
  | { kind: "unreadable" }
  | { kind: "value"; value: JsonValue };

const EMPTY: Held = { kind: "empty" };
const UNREADABLE: Held = { kind: "unreadable" };

/** `char::is_whitespace` of Rust (the Unicode `White_Space` property), as code points. */
const WHITESPACE = new Set([
  0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20, 0x85, 0xa0, 0x1680, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000,
]);

/** `char::is_whitespace || char::is_control` of Rust. */
function isWhitespaceOrControl(codePoint: number): boolean {
  return (
    WHITESPACE.has(codePoint) ||
    (codePoint >= 0x2000 && codePoint <= 0x200a) ||
    codePoint <= 0x1f ||
    (codePoint >= 0x7f && codePoint <= 0x9f)
  );
}

const ASCII_UPPER = /[A-Z]/g;

/** `str::eq_ignore_ascii_case` against an ASCII literal. */
function equalsIgnoringAsciiCase(text: string, literal: string): boolean {
  return text.replace(ASCII_UPPER, (letter) => letter.toLowerCase()) === literal;
}

/**
 * Whether `text` is an absolute `http` or `https` URL with a host, as the core reads one. This
 * is `is_http_url` (`http_url` with `strict_host` false) in
 * `crates/keel-domain/src/fields/validate.rs`, step by step: it decides whether a stored URL
 * reads as a value, so it must agree with the Rust function and not with any URL parser.
 */
export function isHttpUrl(text: string): boolean {
  for (const char of text) {
    if (isWhitespaceOrControl(char.codePointAt(0) ?? 0)) return false;
  }
  const separator = text.indexOf("://");
  if (separator < 0) return false;
  const scheme = text.slice(0, separator);
  const rest = text.slice(separator + 3);
  if (!(equalsIgnoringAsciiCase(scheme, "http") || equalsIgnoringAsciiCase(scheme, "https"))) {
    return false;
  }
  const end = rest.search(/[/?#]/);
  const authority = end < 0 ? rest : rest.slice(0, end);
  const at = authority.lastIndexOf("@");
  const hostPort = at < 0 ? authority : authority.slice(at + 1);
  let host: string;
  let port: string | null;
  if (hostPort.startsWith("[")) {
    const bracketed = hostPort.slice(1);
    const close = bracketed.indexOf("]");
    if (close < 0) return false;
    host = bracketed.slice(0, close);
    const tail = bracketed.slice(close + 1);
    if (tail === "") port = null;
    else if (tail.startsWith(":")) port = tail.slice(1);
    else return false;
  } else {
    const colon = hostPort.lastIndexOf(":");
    host = colon < 0 ? hostPort : hostPort.slice(0, colon);
    port = colon < 0 ? null : hostPort.slice(colon + 1);
  }
  const portOk = port === null || (/^[0-9]+$/.test(port) && Number(port) <= 65535);
  return host !== "" && portOk;
}

/**
 * Whether the system browser may be asked to open `text`: the core reads it as a URL
 * ({@link isHttpUrl}) and it starts with a lower-case `http://` or `https://`, which is what the
 * opener capability's scope (`http://*`, `https://*`, matched case-sensitively) lets through.
 * The string that is checked is the string that is sent.
 */
export function isOpenableUrl(text: string): boolean {
  return isHttpUrl(text) && (text.startsWith("http://") || text.startsWith("https://"));
}

const DATE_SHAPE = /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/;

/**
 * Whether `text` is a date-only value the core reads: `LocalDate::from_str` in
 * `crates/keel-domain/src/time.rs`. The shape is `YYYY-MM-DD` in ASCII digits, the year is 1 to
 * 9999 and the day exists in the month (Gregorian leap years).
 */
export function isLocalDateValue(text: string): boolean {
  if (!DATE_SHAPE.test(text)) return false;
  const year = Number(text.slice(0, 4));
  const month = Number(text.slice(5, 7));
  const day = Number(text.slice(8, 10));
  if (year < 1 || month < 1 || month > 12 || day < 1) return false;
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const days = month === 2 ? (leap ? 29 : 28) : [4, 6, 9, 11].includes(month) ? 30 : 31;
  return day <= days;
}

/** An entity ID: `parse_v7` in `crates/keel-domain/src/ids.rs`, a lower-case hyphenated UUIDv7 of variant RFC 4122. */
const ENTITY_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

/**
 * Whether `payload` is a well-formed payload of the field's current type that the core reads as a
 * value: `FieldValue::parse` plus the checks of `read_value` (`crates/keel-domain/src/fields/mod.rs`).
 * A number is any JSON number, since JSON has no non-finite one; options must be IDs the field
 * has had (deleted ones included) and, in a multi select, distinct.
 */
function payloadFits(field: FieldDef_Serialize, payload: JsonValue | undefined): payload is JsonValue {
  const known = (id: unknown) => field.options.some((option) => option.id === id);
  const isId = (id: unknown): id is string => typeof id === "string" && ENTITY_ID.test(id);
  switch (field.field_type) {
    case "text":
      return typeof payload === "string";
    case "person":
      return isId(payload);
    case "url":
      return typeof payload === "string" && isHttpUrl(payload);
    case "number":
      return typeof payload === "number";
    case "checkbox":
      return typeof payload === "boolean";
    case "date":
      return typeof payload === "string" && isLocalDateValue(payload);
    case "single_select":
      return isId(payload) && known(payload);
    case "multi_select":
      return (
        Array.isArray(payload) &&
        payload.every((id, at) => isId(id) && known(id) && !payload.slice(0, at).includes(id))
      );
    default:
      return false;
  }
}

/**
 * Reads the stored form of a field value, `{"type": <field type>, "value": <payload>}`, the way
 * the core reads it (`read_value` in `keel-domain`): a value stored as another type than the
 * field's current one, or one that is not well formed, is unreadable. The core has no query that
 * reports this, so the rule is repeated here and only decides what is shown.
 */
export function readHeld(field: FieldDef_Serialize, stored: JsonValue | undefined): Held {
  if (stored === undefined || stored === null) return EMPTY;
  if (typeof stored !== "object" || Array.isArray(stored)) return UNREADABLE;
  if (Object.keys(stored).length !== 2 || stored.type !== field.field_type) return UNREADABLE;
  const payload = stored.value;
  return payloadFits(field, payload) ? { kind: "value", value: payload } : UNREADABLE;
}

/** The options of a select field that can be chosen, in display order. */
export function liveOptions(field: FieldDef_Serialize) {
  return field.options
    .filter((option) => !option.tombstone)
    .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : a.id < b.id ? -1 : 1));
}

/** The name of an option, marked when it was deleted; an ID the field never had is shown as deleted too. */
export function optionLabel(field: FieldDef_Serialize, id: string): string {
  const option = field.options.find((candidate) => candidate.id === id);
  return option && !option.tombstone ? option.name : `${option?.name ?? "Unknown option"} (deleted)`;
}

/**
 * What an editor shows while a value is being typed. `draft` is `null` when nothing is being
 * typed; a draft ends when the held value changes (the item was refetched with what was sent, or
 * changed elsewhere), and `reset` ends it by hand.
 */
export function useDraft<T>(held: T) {
  const [draft, setDraft] = useState<{ value: T } | null>(null);
  const heldKey = JSON.stringify(held);
  const [seenKey, setSeenKey] = useState(heldKey);
  if (seenKey !== heldKey) {
    setSeenKey(heldKey);
    setDraft(null);
  }
  return {
    value: draft === null ? held : draft.value,
    edit: (value: T) => setDraft({ value }),
    reset: () => setDraft(null),
  };
}

/** What every field editor is given. */
export type EditorProps<V> = {
  field: FieldDef_Serialize;
  /** What the item holds, as the editor shows it. */
  value: V;
  /** Sends the value of the field (`null` clears it); false when the core refused it. */
  onSet: (value: JsonValue | null) => Promise<boolean>;
  /** The core refused the last edit of this field. */
  invalid: boolean;
};
