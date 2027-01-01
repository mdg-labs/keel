import type {
  FieldChange_Serialize,
  FieldDef_Serialize,
  HistoryEntry_Serialize,
  JsonValue,
} from "@/lib/bindings.gen";
import { formatLocalDate } from "./format-time";
import { type HistoryNames, NAME_PLACEHOLDER } from "./use-history-names";

/**
 * Every command the core records: `Command::NAMES` of `keel-core`, and the commits it writes
 * besides (a new workspace, merge repairs and the schema's repair; a migration is told by its
 * prefix).
 */
const COMMAND_LABELS: Record<string, string> = {
  create_workspace: "Created the workspace",
  rename_workspace: "Renamed the workspace",
  create_person: "Created the person",
  update_person: "Updated the person",
  delete_person: "Deleted the person",
  restore_person: "Restored the person",
  create_project: "Created the project",
  rename_project: "Renamed the project",
  delete_project: "Deleted the project",
  restore_project: "Restored the project",
  set_project_key_prefix: "Changed the project key prefix",
  set_project_workflow: "Changed the project workflow",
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
  create_workflow: "Created the workflow",
  rename_workflow: "Renamed the workflow",
  add_status: "Added a status",
  rename_status: "Renamed a status",
  reorder_status: "Reordered the statuses",
  set_status_category: "Changed a status category",
  set_transitions: "Changed the allowed transitions",
  delete_status: "Deleted a status",
  create_field: "Created the field",
  rename_field: "Renamed the field",
  set_field_required: "Changed whether the field is required",
  add_field_option: "Added a field option",
  rename_field_option: "Renamed a field option",
  reorder_field_option: "Reordered the field options",
  delete_field_option: "Deleted a field option",
  change_field_type: "Changed the field type",
  delete_field: "Deleted the field",
  restore_field: "Restored the field",
  enable_field_for_project: "Enabled a field",
  disable_field_for_project: "Disabled a field",
  create_view: "Created the view",
  rename_view: "Renamed the view",
  update_view: "Updated the view",
  reorder_view: "Reordered the view",
  delete_view: "Deleted the view",
  restore_view: "Restored the view",
  add_dependency: "Added a dependency",
  remove_dependency: "Removed a dependency",
  add_attachment: "Added an attachment",
  remove_attachment: "Removed an attachment",
  batch: "Made several changes",
  normalize_keys: "Repaired the item key",
  normalize_ranks: "Repaired the order of items",
  "repair:schema-register": "Repaired the workspace format version",
  unknown: "Unknown command",
};

/** What a command did, in words; a command this version does not know is shown by its name. */
export function commandLabel(command: string): string {
  if (command.startsWith("migrate:")) return "Upgraded the workspace format";
  return COMMAND_LABELS[command] ?? command;
}

/** What kind of change an entry tells of; the timeline draws an icon for each. */
export type EntryKind =
  | "created"
  | "edited"
  | "moved"
  | "status"
  | "people"
  | "attachment"
  | "dependency"
  | "deleted"
  | "restored";

/** The kind of the commands that do not edit. */
const COMMAND_KINDS: Record<string, EntryKind> = {
  create_item: "created",
  create_project: "created",
  create_person: "created",
  create_workflow: "created",
  create_field: "created",
  create_view: "created",
  move_item: "moved",
  reorder_item: "moved",
  reorder_view: "moved",
  normalize_ranks: "moved",
  set_status: "status",
  set_assignees: "people",
  add_attachment: "attachment",
  remove_attachment: "attachment",
  add_dependency: "dependency",
  remove_dependency: "dependency",
  delete_item: "deleted",
  delete_project: "deleted",
  delete_person: "deleted",
  delete_field: "deleted",
  delete_view: "deleted",
  restore_item: "restored",
  restore_project: "restored",
  restore_person: "restored",
  restore_field: "restored",
  restore_view: "restored",
};

/**
 * The command an entry reads as. The name of a batch (a CSV import, a card dropped in another
 * column) says nothing about one entity, so a creation and a dependency are told from the changes.
 */
function entryCommand(entry: HistoryEntry_Serialize): string {
  if (entry.command !== "batch") return entry.command;
  const changed = (field: string) => entry.changes.find((change) => change.field === field);
  if (entry.entity.type === "dependency") {
    if (changed("from")) return "add_dependency";
    return changed("deleted")?.new === true ? "remove_dependency" : entry.command;
  }
  const kind = changed("kind");
  const createdItem = entry.entity.type === "node" && kind?.old === null && kind.new !== "project";
  return createdItem ? "create_item" : entry.command;
}

/**
 * The commands whose name does not say what happened to an entity they wrote: a batch, and the two
 * that also move items to another status.
 */
const KINDS_FROM_CHANGES = new Set(["batch", "delete_status", "set_project_workflow"]);

function changesKind(changes: FieldChange_Serialize[]): EntryKind {
  const has = (...fields: string[]) => changes.some((change) => fields.includes(change.field));
  const deleted = changes.find((change) => change.field === "deleted");
  if (deleted) return deleted.new === true ? "deleted" : "restored";
  if (changes.some((change) => change.field === "kind" && change.old === null)) return "created";
  const mark = changes.find((change) => change.field === "deleted_with");
  if (mark) return mark.new === null ? "restored" : "deleted";
  if (has("status_id")) return "status";
  if (changes.some((change) => change.field.startsWith("assignee_ids."))) return "people";
  if (has("attachments")) return "attachment";
  return has("parent", "position", "rank") ? "moved" : "edited";
}

export function entryKind(entry: HistoryEntry_Serialize): EntryKind {
  const command = entryCommand(entry);
  if (KINDS_FROM_CHANGES.has(command)) return changesKind(entry.changes);
  return COMMAND_KINDS[command] ?? "edited";
}

/** What a new item holds that nobody set: its identity and its place. */
const CREATION_BOOKKEEPING = new Set(["id", "kind", "key", "rank", "parent", "position"]);

/** The properties of a dependency's row that the names of its two items stand for. */
const DEPENDENCY_ENDS = new Set(["from", "to", "kind"]);

/** Whether the command's name, or the names of a dependency's items, already say `change`. */
function isImplied(command: string, entry: HistoryEntry_Serialize, change: FieldChange_Serialize) {
  const { field } = change;
  if (entry.entity.type === "dependency" && DEPENDENCY_ENDS.has(field)) return true;
  switch (command) {
    case "create_item":
      return CREATION_BOOKKEEPING.has(field);
    case "delete_item":
    case "delete_project":
    case "delete_person":
    case "delete_field":
    case "delete_view":
      return field === "deleted" && change.new === true;
    case "delete_status":
    case "delete_field_option":
      // `statuses.<id>.deleted` or `options.<id>.deleted`
      return field.endsWith(".deleted") && change.new === true;
    case "restore_project":
    case "restore_person":
    case "restore_field":
    case "restore_view":
      return field === "deleted" && change.new === false;
    case "restore_item":
      return (
        (field === "deleted" && change.new === false) ||
        (field === "deleted_with" && change.new === null)
      );
    case "reorder_item":
    case "reorder_view":
    case "normalize_ranks":
      return field === "rank";
    case "reorder_status":
    case "reorder_field_option":
      // `statuses.<id>.rank` or `options.<id>.rank`
      return field.endsWith(".rank");
    case "add_attachment":
    case "remove_attachment":
      return field === "attachments";
    case "add_dependency":
    case "remove_dependency":
      return field === "deleted";
    default:
      return false;
  }
}

/**
 * The commands whose name says no more than the changes they make. A renamed status or option and
 * an updated person keep their name: the line alone (`statuses.<id>.name`, `display_name`) would
 * not say what happened.
 */
const RESTATED_BY_CHANGES = new Set([
  "batch",
  "update_item",
  "set_status",
  "set_assignees",
  "set_field_value",
  "set_description",
  "move_item",
  "delete_item",
  "rename_project",
  "rename_workspace",
  "rename_workflow",
  "rename_field",
  "rename_view",
  "set_field_required",
]);

/**
 * The commands that change items too, whose entries need the name to say why. The entry that holds
 * the change named here is about what the command set, and that line says it.
 */
const RESTATED_BY_OWN_CHANGE: Record<string, string> = {
  set_project_workflow: "workflow_id",
  change_field_type: "type",
};

/** A field a project enabled or disabled: `field_ids.<field>`, with `true` or nothing. */
const ENABLED_FIELD = "field_ids.";

/**
 * What an entry says, each thing once: the changes that tell something the command's name does not,
 * and that name (`summary`) only where it tells something the listed changes do not.
 */
export function entryContent(entry: HistoryEntry_Serialize): {
  summary: string | null;
  changes: FieldChange_Serialize[];
} {
  const command = entryCommand(entry);
  const changes = entry.changes.filter((change) => !isImplied(command, entry, change));
  // Lines that say which fields were enabled or disabled stand for the command that did it.
  const restated =
    changes.length > 0 &&
    (RESTATED_BY_CHANGES.has(command) ||
      changes.some((change) => change.field === RESTATED_BY_OWN_CHANGE[command]) ||
      changes.every((change) => change.field.startsWith(ENABLED_FIELD)));
  return { summary: restated ? null : commandLabel(command), changes };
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

function describeEnabledField(change: FieldChange_Serialize, fieldId: string, names: HistoryNames): string {
  const label = change.new === true ? "Field enabled" : "Field disabled";
  const lookup = names.field(fieldId);
  if (lookup.state === "pending") return `${label}: ${NAME_PLACEHOLDER}`;
  if (lookup.state === "unknown") return `${label}: unknown field`;
  const { name, tombstone } = lookup.field;
  return `${label}: ${tombstone === null ? name : `${name} (deleted)`}`;
}

function characters(count: number): string {
  return `${count} character${count === 1 ? "" : "s"}`;
}

export const DESCRIPTION_EDITED = "Edited the description";

/** The size of an edit of the description, never its text; `null` when the history holds none. */
export function descriptionSize(change: FieldChange_Serialize): string | null {
  const delta = change.delta;
  if (!delta) return null;
  const net = delta.added - delta.removed;
  const size =
    net === 0 ? "same length" : `${characters(Math.abs(net))} ${net > 0 ? "longer" : "shorter"}`;
  return `${size}: ${delta.added} added, ${delta.removed} removed`;
}

const SIZED_LABELS: Record<string, string> = {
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
  if (field === "description") {
    const size = descriptionSize(change);
    return size === null ? DESCRIPTION_EDITED : `${DESCRIPTION_EDITED} (${size})`;
  }
  if (field === "…") return plain(change.new);
  if (field.startsWith("fields.")) return describeFieldValue(change, field.slice("fields.".length), names);
  if (field.startsWith(ENABLED_FIELD)) {
    return describeEnabledField(change, field.slice(ENABLED_FIELD.length), names);
  }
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
