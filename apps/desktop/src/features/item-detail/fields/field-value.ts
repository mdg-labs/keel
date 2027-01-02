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

/**
 * Whether the system browser may be asked to open `text`. This is a rule about what the app may
 * hand to the operating system, not about what the core reads: `text` starts with a lower-case
 * `http://` or `https://` (what the opener capability's scope, `http://*` and `https://*`,
 * matched case-sensitively, lets through), has a host after it, and holds no whitespace and no
 * control character, which the scope's `*` would otherwise let through into the handler's command
 * line. The string that is checked is the string that is sent.
 */
export function isOpenableUrl(text: string): boolean {
  const prefix = text.startsWith("https://") ? "https://" : text.startsWith("http://") ? "http://" : null;
  if (prefix === null) return false;
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    if (/\s/u.test(char) || code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return false;
  }
  const host = text.slice(prefix.length).split(/[/?#]/u, 1)[0];
  return host !== "";
}

/** How many characters at the end of an address are kept when its middle is cut. */
const ADDRESS_END = 8;

/**
 * An address as it is shown at rest, in three parts: the host, the middle that is cut where the
 * address does not fit, and the end that is always kept. `https://` is left out, as it takes the
 * room of the host and the path; any other scheme stays with the host. A middle too short to be
 * worth cutting is left to the end. The host ends at a backslash too, as a browser reads an `http`
 * address: what follows it names no site.
 */
export function splitAddress(address: string): [string, string, string] {
  const found = /^([A-Za-z][A-Za-z0-9+.-]*:\/\/)([/\\]*[^/\\?#]*)([\s\S]*)$/u.exec(address);
  const [, scheme = "", authority = "", path = address] = found ?? [];
  const host = (scheme === "https://" ? "" : scheme) + authority;
  const characters = Array.from(path);
  const cut = characters.length > ADDRESS_END + 3 ? characters.length - ADDRESS_END : 0;
  return [host, characters.slice(0, cut).join(""), characters.slice(cut).join("")];
}

/**
 * What an item holds for a field. `unreadable` is the core's answer (`unreadable_fields` of the
 * item): a stored value the core does not read for the field's current type. Otherwise the stored
 * form of a value, `{"type": <field type>, "value": <payload>}`, is opened for its payload.
 */
export function heldOf(stored: JsonValue | undefined, unreadable: boolean): Held {
  if (unreadable) return UNREADABLE;
  if (stored === undefined || stored === null) return EMPTY;
  if (typeof stored === "object" && !Array.isArray(stored) && stored.value !== undefined) {
    return { kind: "value", value: stored.value };
  }
  return UNREADABLE;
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

/** The name of a value button: the field's, followed by the value it shows. */
export function valueName(field: string, shown: string | null): string {
  return shown === null ? field : `${field}: ${shown}`;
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
  /** The workspace is read-only: the editor shows the value and sends nothing. */
  disabled: boolean;
};
