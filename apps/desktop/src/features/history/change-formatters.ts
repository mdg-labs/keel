import type { FieldChange_Serialize, FieldDef_Serialize, JsonValue } from "@/lib/bindings.gen";
import { formatLocalDate } from "./format-time";
import { type HistoryNames, NAME_PLACEHOLDER } from "./use-history-names";

const COMMAND_LABELS: Record<string, string> = {
  create_item: "Created the item",
  update_item: "Updated the item",
  set_status: "Changed the status",
  set_assignees: "Changed the assignees",
  set_field_value: "Changed a field value",
  set_description: "Edited the description",
  move_item: "Moved the item",
  reorder_item: "Reordered the item",
  delete_item: "Deleted the item",
  restore_item: "Restored the item",
  add_dependency: "Added a dependency",
  remove_dependency: "Removed a dependency",
  add_attachment: "Added an attachment",
  remove_attachment: "Removed an attachment",
  normalize_keys: "Repaired the item key",
  normalize_ranks: "Repaired the order of items",
  unknown: "Unknown command",
};

/** What a command did, in words; a command this version does not know is shown by its name. */
export function commandLabel(command: string): string {
  return COMMAND_LABELS[command] ?? command;
}

/** A stored value as plain text: text as it is, lists joined, anything else as JSON. */
function plain(value: JsonValue): string {
  if (value === null) return "none";
  if (typeof value === "string") return value;
  if (Array.isArray(value)) return value.map(plain).join(", ");
  if (typeof value === "object") return JSON.stringify(value);
  return String(value);
}

type Tagged = { type: string; value: JsonValue };

function isTagged(value: JsonValue): value is Tagged {
  return (
    value !== null &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    typeof value.type === "string" &&
    "value" in value &&
    Object.keys(value).length === 2
  );
}

/** `Label: before → after`, or the shorter forms when a side holds nothing. */
function shift(label: string, before: string | null, after: string | null): string {
  if (before === null && after === null) return `${label} changed`;
  if (before === null) return `${label}: ${after}`;
  if (after === null) return `${label} cleared (was ${before})`;
  return `${label}: ${before} → ${after}`;
}

function sides(
  change: FieldChange_Serialize,
  show: (value: JsonValue) => string,
): [string | null, string | null] {
  return [
    change.old === null ? null : show(change.old),
    change.new === null ? null : show(change.new),
  ];
}

function optionName(field: FieldDef_Serialize, id: string): string {
  const option = field.options.find((candidate) => candidate.id === id);
  if (!option) return "unknown option";
  return option.tombstone ? `${option.name} (deleted)` : option.name;
}

/** The payload of a value stored as the field's type; `null` when it is not of that shape. */
function showPayload(field: FieldDef_Serialize, payload: JsonValue, names: HistoryNames): string | null {
  switch (field.field_type) {
    case "text":
    case "url":
      return typeof payload === "string" ? payload : null;
    case "number":
      return typeof payload === "number" ? String(payload) : null;
    case "checkbox":
      return typeof payload === "boolean" ? (payload ? "Yes" : "No") : null;
    case "date":
      return typeof payload === "string" ? formatLocalDate(payload) : null;
    case "person":
      return typeof payload === "string" ? names.person(payload) : null;
    case "single_select":
      return typeof payload === "string" ? optionName(field, payload) : null;
    case "multi_select":
      return Array.isArray(payload) && payload.every((id) => typeof id === "string")
        ? payload.length === 0
          ? "none"
          : payload.map((id) => optionName(field, id as string)).join(", ")
        : null;
  }
}

/**
 * A stored custom field value as the field's current definition shows it; a value stored as
 * another type (the field's type changed since) is shown plainly.
 */
function showStored(stored: JsonValue, field: FieldDef_Serialize, names: HistoryNames): string {
  if (isTagged(stored) && stored.type === field.field_type) {
    const shown = showPayload(field, stored.value, names);
    if (shown !== null) return shown;
  }
  return plain(isTagged(stored) ? stored.value : stored);
}

function describeFieldValue(change: FieldChange_Serialize, fieldId: string, names: HistoryNames): string {
  const lookup = names.field(fieldId);
  if (lookup.state === "pending") {
    const [before, after] = sides(change, () => NAME_PLACEHOLDER);
    return shift(NAME_PLACEHOLDER, before, after);
  }
  if (lookup.state === "unknown") {
    const [before, after] = sides(change, (value) => plain(isTagged(value) ? value.value : value));
    return shift(change.field, before, after);
  }
  const { field } = lookup;
  const [before, after] = sides(change, (value) => showStored(value, field, names));
  return shift(field.name, before, after);
}

function characters(count: number): string {
  return `${count} character${count === 1 ? "" : "s"}`;
}

/** The size of an edit of the description, never its text. */
function describeDescription(change: FieldChange_Serialize): string {
  const delta = change.delta;
  if (!delta) return "Edited the description";
  const net = delta.added - delta.removed;
  const size =
    net === 0 ? "same length" : `${characters(Math.abs(net))} ${net > 0 ? "longer" : "shorter"}`;
  return `Edited the description (${size}: ${delta.added} added, ${delta.removed} removed)`;
}

const SIZED_LABELS: Record<string, string> = {
  field_ids: "Enabled fields",
  attachments: "Attachments",
};

function text(show: (value: string) => string) {
  return (value: JsonValue) => (typeof value === "string" ? show(value) : plain(value));
}

/**
 * One field change as a line of text. The names of statuses, options and people come from
 * `names`; a field this version does not know is shown by its raw name with its values as plain
 * text. Values are text, never markup.
 */
export function describeChange(change: FieldChange_Serialize, names: HistoryNames): string {
  const { field } = change;
  if (field === "description") return describeDescription(change);
  if (field === "…") return plain(change.new);
  if (field.startsWith("fields.")) return describeFieldValue(change, field.slice("fields.".length), names);
  if (field.startsWith("assignee_ids.")) {
    const person = names.person(field.slice("assignee_ids.".length));
    return change.new === true ? `Assigned ${person}` : `Unassigned ${person}`;
  }
  if (field.startsWith("key_aliases.")) {
    const alias = field.slice("key_aliases.".length);
    return change.new === true ? `Key alias added: ${alias}` : `Key alias removed: ${alias}`;
  }
  if (change.delta) {
    const label = SIZED_LABELS[field] ?? field;
    return `${label} changed (${change.delta.added} added, ${change.delta.removed} removed)`;
  }
  const show = (label: string, how: (value: JsonValue) => string = plain) => {
    const [before, after] = sides(change, how);
    return shift(label, before, after);
  };
  switch (field) {
    case "title":
      return show("Title");
    case "kind":
      return show("Kind");
    case "key":
      return show("Key");
    case "status_id":
      return show("Status", text(names.status));
    case "workflow_id":
      return show("Workflow", text(names.workflow));
    case "priority":
      return show("Priority");
    case "start_date":
      return show("Start date", text((date) => formatLocalDate(date)));
    case "due_date":
      return show("Due date", text((date) => formatLocalDate(date)));
    case "next_item_number":
      return show("Item counter");
    case "rank":
      return "Order changed";
    case "parent":
      if (change.old === null) return "Placed under a parent";
      return change.new === null ? "Detached from its parent" : "Moved under another parent";
    case "position": {
      const place = (value: JsonValue) => (typeof value === "number" ? String(value + 1) : plain(value));
      return show("Position", place);
    }
    case "in_tree":
      return change.new === false ? "Removed from the hierarchy" : "Put back in the hierarchy";
    case "deleted":
      return change.new === true ? "Deleted" : "Restored";
    case "deleted_with":
      return change.new === null ? "Deletion mark cleared" : "Deleted along with an ancestor";
    default:
      return show(field);
  }
}
