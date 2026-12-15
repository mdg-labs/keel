import type {
  Compare,
  CustomOp,
  DateFilter,
  NodeKind,
  Priority,
  StatusCategory,
  TextOp,
} from "@/lib/bindings.gen";
import {
  CATEGORIES,
  type Condition,
  type DateCondition,
  isLocalDate,
  ITEM_KINDS,
  MAX_LIST_VALUES,
  PRIORITIES,
  withinLimits,
} from "./ast";

/**
 * The filter bar's conditions as the URL carries them: the value of the `filter` search
 * parameter, a plain JSON value with a version so that a later shape can be told from this one.
 * A saved view stores it unchanged.
 *
 * `{"v":1,"all":[{"field":"status","is":["<status id>"]},{"field":"due","not":true,"date":{"op":"overdue"}}]}`
 */
export type FilterParam = { v: 1; all: Condition[] };

/** What the list can be grouped by (the `group` search parameter). */
export const GROUP_BYS = ["status", "assignee", "priority", "kind", "parent"] as const;
export type GroupBy = (typeof GROUP_BYS)[number];

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The strings of `value` that are in `allowed` (or any non-empty string), once each, up to the list limit. */
function strings<T extends string>(value: unknown, allowed?: readonly T[]): T[] {
  if (!Array.isArray(value)) return [];
  const kept = new Set<T>();
  for (const entry of value) {
    if (typeof entry !== "string" || entry === "") continue;
    if (allowed && !allowed.includes(entry as T)) continue;
    kept.add(entry as T);
    if (kept.size >= MAX_LIST_VALUES) break;
  }
  return [...kept];
}

function parseDate(value: unknown): DateCondition | null {
  if (!isRecord(value)) return null;
  switch (value.op) {
    case "before":
    case "after":
      return isLocalDate(value.date) ? { op: value.op, date: value.date } : null;
    case "between":
      return isLocalDate(value.from) && isLocalDate(value.to)
        ? { op: "between", from: value.from, to: value.to }
        : null;
    case "empty":
    case "overdue":
    case "next7":
      return { op: value.op };
    default:
      return null;
  }
}

const COMPARES: readonly Compare[] = [
  "equals",
  "greater",
  "greater_or_equal",
  "less",
  "less_or_equal",
];
const TEXT_OPS: readonly TextOp[] = ["equals", "contains"];

function parseDateFilter(value: unknown): DateFilter | null {
  if (!isRecord(value)) return null;
  switch (value.type) {
    case "before":
    case "after":
      return isLocalDate(value.date) ? { type: value.type, date: value.date } : null;
    case "between":
      return isLocalDate(value.from) && isLocalDate(value.to)
        ? { type: "between", from: value.from, to: value.to }
        : null;
    case "empty":
      return { type: "empty" };
    default:
      return null;
  }
}

/** The operator of a custom field's condition from untrusted input, or `null` when it names nothing to compare with. */
function parseCustomOp(value: unknown): CustomOp | null {
  if (!isRecord(value)) return null;
  switch (value.type) {
    case "is_empty":
      return { type: "is_empty" };
    case "text": {
      const text = typeof value.value === "string" ? value.value.trim() : "";
      const op = TEXT_OPS.find((candidate) => candidate === value.op);
      return op && text !== "" ? { type: "text", op, value: text } : null;
    }
    case "number": {
      const op = COMPARES.find((candidate) => candidate === value.op);
      return op && typeof value.value === "number" && Number.isFinite(value.value)
        ? { type: "number", op, value: value.value }
        : null;
    }
    case "date": {
      const date = parseDateFilter(value.date);
      return date ? { type: "date", date } : null;
    }
    case "options": {
      const options = strings(value.options);
      return options.length > 0 ? { type: "options", options } : null;
    }
    case "people": {
      const people = strings(value.people);
      return people.length > 0 ? { type: "people", people } : null;
    }
    case "checkbox":
      return typeof value.value === "boolean" ? { type: "checkbox", value: value.value } : null;
    default:
      return null;
  }
}

/** One condition from untrusted input, or `null` when nothing of it can be kept. */
function parseCondition(value: unknown): Condition | null {
  if (!isRecord(value)) return null;
  const negated = value.not === true ? ({ not: true } as const) : {};
  switch (value.field) {
    case "status": {
      const is = strings(value.is);
      return is.length > 0 ? { ...negated, field: "status", is } : null;
    }
    case "category": {
      const is = strings<StatusCategory>(value.is, CATEGORIES);
      return is.length > 0 ? { ...negated, field: "category", is } : null;
    }
    case "kind": {
      const is = strings<NodeKind>(value.is, ITEM_KINDS);
      return is.length > 0 ? { ...negated, field: "kind", is } : null;
    }
    case "assignee": {
      const is = strings(value.is);
      const unassigned = value.unassigned === true;
      if (is.length === 0 && !unassigned) return null;
      return { ...negated, field: "assignee", is, ...(unassigned ? { unassigned: true } : {}) };
    }
    case "priority": {
      const is = strings<Priority>(value.is, PRIORITIES);
      const none = value.none === true;
      if (is.length === 0 && !none) return null;
      return { ...negated, field: "priority", is, ...(none ? { none: true } : {}) };
    }
    case "start":
    case "due": {
      const date = parseDate(value.date);
      // The overdue preset is about the due date only.
      if (!date || (date.op === "overdue" && value.field !== "due")) return null;
      return { ...negated, field: value.field, date };
    }
    case "title": {
      const contains = typeof value.contains === "string" ? value.contains.trim() : "";
      return contains === "" ? null : { ...negated, field: "title", contains };
    }
    case "custom": {
      const op = parseCustomOp(value.op);
      if (typeof value.fieldId !== "string" || value.fieldId === "" || !op) return null;
      return { ...negated, field: "custom", fieldId: value.fieldId, op };
    }
    default:
      return null;
  }
}

/**
 * Reads the `filter` search parameter. It is total: what is not a known condition is dropped,
 * and so is every condition after the one that would take the merged filter past the core's
 * limits, so what comes back never makes the core refuse the query for its shape.
 */
export function parseFilterParam(value: unknown): FilterParam | undefined {
  if (!isRecord(value) || value.v !== 1 || !Array.isArray(value.all)) return undefined;
  const conditions: Condition[] = [];
  for (const entry of value.all) {
    const condition = parseCondition(entry);
    if (condition) conditions.push(condition);
  }
  return toFilterParam(withinLimits(conditions));
}

/** The URL value of the conditions; `undefined` for none, so the parameter is left out. */
export function toFilterParam(conditions: readonly Condition[]): FilterParam | undefined {
  return conditions.length === 0 ? undefined : { v: 1, all: [...conditions] };
}

export function conditionsOf(param: FilterParam | undefined): Condition[] {
  return param ? param.all : [];
}

export function parseGroup(value: unknown): GroupBy | undefined {
  return GROUP_BYS.find((group) => group === value);
}
