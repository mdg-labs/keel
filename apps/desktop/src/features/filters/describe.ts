import { DELETED_PERSON } from "@/features/items/assignees";
import type {
  Compare,
  CustomOp,
  DateFilter,
  FieldDef_Serialize,
  NodeKind,
  PersonId,
  Person_Serialize,
  Priority,
  StatusCategory,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import type { Condition, ConditionField, CustomCondition, DateCondition } from "./ast";
import { availability, type CustomFieldLookup } from "./custom/ops";

/** What a condition picks its values from: the project's workflow and the workspace's people. */
export type FilterLookups = {
  /** The live statuses of the project's workflow, in display order. */
  statuses: readonly Status_Serialize[];
  /** Every person of the workspace, deleted ones included. */
  people: ReadonlyMap<PersonId, Person_Serialize>;
  /** The custom fields enabled for the project, as far as they are known. */
  fields: CustomFieldLookup;
};

export const DELETED_STATUS = "deleted status";

export const FIELD_LABELS: Record<ConditionField, string> = {
  status: "Status",
  category: "Status category",
  assignee: "Assignee",
  priority: "Priority",
  kind: "Kind",
  start: "Start date",
  due: "Due date",
  title: "Title",
};

export const CATEGORY_LABELS: Record<StatusCategory, string> = {
  todo: "To do",
  in_progress: "In progress",
  done: "Done",
};

export const PRIORITY_LABELS: Record<Priority, string> = {
  urgent: "Urgent",
  high: "High",
  medium: "Medium",
  low: "Low",
};

export const KIND_LABELS: Record<NodeKind, string> = {
  project: "Project",
  epic: "Epic",
  task: "Task",
  subtask: "Subtask",
};

/** The name of a status of the project's workflow; anything else (deleted, or another workflow's) is "deleted status". */
export function statusLabel(id: StatusId, lookups: FilterLookups): string {
  return lookups.statuses.find((status) => status.id === id)?.name ?? DELETED_STATUS;
}

export function personLabel(id: PersonId, lookups: FilterLookups): string {
  const person = lookups.people.get(id);
  return person && !person.tombstone ? person.display_name : DELETED_PERSON;
}

export function dateLabel(date: DateCondition): string {
  switch (date.op) {
    case "before":
      return `before ${date.date}`;
    case "after":
      return `after ${date.date}`;
    case "between":
      return `between ${date.from} and ${date.to}`;
    case "empty":
      return "is empty";
    case "overdue":
      return "is overdue";
    case "next7":
      return "is in the next 7 days";
  }
}

/** What a chip says of a condition on a custom field that the project no longer has (or no longer in that type). */
export const FIELD_UNAVAILABLE = "Field no longer available";
/** What a chip says of a condition on a custom field while the project's fields are not known. */
export const FIELD_UNKNOWN = "Custom field condition";

const quote = (text: string) => `“${text}”`;

const NUMBER_PHRASES: Record<Compare, string> = {
  equals: "is",
  greater: "is greater than",
  greater_or_equal: "is at least",
  less: "is less than",
  less_or_equal: "is at most",
};

/** `phrase` as it reads under a negation: "is at least 5" becomes "is not at least 5". */
const negated = (phrase: string) =>
  phrase.startsWith("is ") ? `is not ${phrase.slice(3)}` : `not ${phrase}`;

function dateFilterLabel(date: DateFilter): string {
  switch (date.type) {
    case "empty":
      return "is empty";
    case "between":
      return dateLabel({ op: "between", from: date.from, to: date.to });
    default:
      return dateLabel({ op: date.type, date: date.date });
  }
}

function optionLabel(def: FieldDef_Serialize, id: string): string {
  return def.options.find((option) => option.id === id)?.name ?? "deleted option";
}

function customPhrase(
  op: CustomOp,
  not: boolean,
  def: FieldDef_Serialize,
  lookups: FilterLookups,
): string {
  const phrase = (() => {
    switch (op.type) {
      case "is_empty":
        return "is empty";
      case "text":
        return `${op.op === "equals" ? "is" : "contains"} ${quote(op.value)}`;
      case "number":
        return `${NUMBER_PHRASES[op.op]} ${op.value}`;
      case "date":
        return dateFilterLabel(op.date);
      case "options":
        return `is ${op.options.map((id) => optionLabel(def, id)).join(", ")}`;
      case "people":
        return `is ${op.people.map((id) => personLabel(id, lookups)).join(", ")}`;
      case "checkbox":
        return `is ${op.value ? "checked" : "unchecked"}`;
    }
  })();
  if (!not) return phrase;
  return op.type === "text" && op.op === "contains"
    ? `does not contain ${quote(op.value)}`
    : negated(phrase);
}

function describeCustom(condition: CustomCondition, lookups: FilterLookups): string {
  const found = availability(condition, lookups.fields);
  if (found.status === "stale") return FIELD_UNAVAILABLE;
  if (found.status === "unknown") return FIELD_UNKNOWN;
  return `${found.def.name} ${customPhrase(condition.op, condition.not === true, found.def, lookups)}`;
}

/** One line for the chip of a condition, as "Status is To do, Done" or "Due date is not overdue". */
export function describeCondition(condition: Condition, lookups: FilterLookups): string {
  if (condition.field === "custom") return describeCustom(condition, lookups);
  const label = FIELD_LABELS[condition.field];
  const is = condition.not ? "is not" : "is";
  switch (condition.field) {
    case "status":
      return `${label} ${is} ${condition.is.map((id) => statusLabel(id, lookups)).join(", ")}`;
    case "category":
      return `${label} ${is} ${condition.is.map((category) => CATEGORY_LABELS[category]).join(", ")}`;
    case "kind":
      return `${label} ${is} ${condition.is.map((kind) => KIND_LABELS[kind]).join(", ")}`;
    case "assignee":
      return `${label} ${is} ${[
        ...condition.is.map((id) => personLabel(id, lookups)),
        ...(condition.unassigned ? ["Unassigned"] : []),
      ].join(", ")}`;
    case "priority":
      return `${label} ${is} ${[
        ...condition.is.map((priority) => PRIORITY_LABELS[priority]),
        ...(condition.none ? ["No priority"] : []),
      ].join(", ")}`;
    case "start":
    case "due": {
      const phrase = dateLabel(condition.date);
      if (!condition.not) return `${label} ${phrase}`;
      return phrase.startsWith("is ") ? `${label} is not ${phrase.slice(3)}` : `${label} not ${phrase}`;
    }
    case "title":
      return `${label} ${condition.not ? "does not contain" : "contains"} “${condition.contains}”`;
  }
}
