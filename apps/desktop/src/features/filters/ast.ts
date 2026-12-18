import type {
  CustomOp,
  DateFilter,
  FieldId,
  Filter_Deserialize,
  LocalDate,
  NodeId,
  NodeKind,
  PersonId,
  Predicate_Deserialize,
  Priority,
  StatusCategory,
  StatusId,
} from "@/lib/bindings.gen";

/** `MAX_FILTER_DEPTH` in `crates/keel-domain/src/filter.rs`: the root is depth 1. */
export const MAX_FILTER_DEPTH = 16;
/** `MAX_FILTER_NODES` in `crates/keel-domain/src/filter.rs`: every `and`, `not` and predicate. */
export const MAX_FILTER_NODES = 256;
/** `MAX_LIST_VALUES` in `crates/keel-domain/src/filter.rs`: the values of one predicate's list. */
export const MAX_LIST_VALUES = 100;
/** `MAX_SORT_KEYS` in `crates/keel-domain/src/filter.rs`. */
export const MAX_SORT_KEYS = 8;

/** The kinds a list or a board shows, and so the kinds a condition can pick from. */
export const ITEM_KINDS = ["epic", "task", "subtask"] as const satisfies readonly NodeKind[];
export const PRIORITIES = ["urgent", "high", "medium", "low"] as const satisfies readonly Priority[];
export const CATEGORIES = ["todo", "in_progress", "done"] as const satisfies readonly StatusCategory[];

export type ConditionField =
  | "status"
  | "category"
  | "assignee"
  | "priority"
  | "kind"
  | "start"
  | "due"
  | "title";

export const CONDITION_FIELDS: readonly ConditionField[] = [
  "status",
  "category",
  "assignee",
  "priority",
  "kind",
  "start",
  "due",
  "title",
];

/**
 * A condition on a date. `overdue` and `next7` are relative: they are turned into dates when the
 * query is built, so a view that holds one stays "overdue" tomorrow.
 */
export type DateCondition =
  | { op: "before" | "after"; date: LocalDate }
  | { op: "between"; from: LocalDate; to: LocalDate }
  | { op: "empty" }
  | { op: "overdue" }
  | { op: "next7" };

/**
 * One condition of the filter bar. The bar's conditions are AND-ed; `not` negates one. This plain
 * value is also what the URL carries (`url.ts`), so it holds no ID the core would not know and
 * no derived data.
 */
export type ConditionBody =
  | { field: "status"; is: StatusId[] }
  | { field: "category"; is: StatusCategory[] }
  | { field: "assignee"; is: PersonId[]; unassigned?: true }
  | { field: "priority"; is: Priority[]; none?: true }
  | { field: "kind"; is: NodeKind[] }
  | { field: "start" | "due"; date: DateCondition }
  | { field: "title"; contains: string };
export type BuiltinCondition = { not?: true } & ConditionBody;

/**
 * A condition on one custom field of the project: the field and the core's own operator on it
 * (`CustomOp`), so that what the URL carries is what the query sends.
 */
export type CustomBody = { field: "custom"; fieldId: FieldId; op: CustomOp };
export type CustomCondition = { not?: true } & CustomBody;
export type Condition = BuiltinCondition | CustomCondition;

const LOCAL_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/**
 * The UTC midnight that starts `day`, `offsetDays` later. `Date.UTC` reads the years 0 to 99 as
 * 1900 to 1999, so the year is set on its own.
 */
export function utcDate(day: LocalDate, offsetDays = 0): Date {
  const [year, month, date] = day.split("-").map(Number) as [number, number, number];
  const moved = new Date(0);
  moved.setUTCFullYear(year, month - 1, date + offsetDays);
  return moved;
}

/** Whether `value` is a real calendar day written `YYYY-MM-DD`. */
export function isLocalDate(value: unknown): value is LocalDate {
  if (typeof value !== "string") return false;
  const match = LOCAL_DATE.exec(value);
  if (!match) return false;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = utcDate(value);
  return (
    year >= 1 &&
    date.getUTCFullYear() === year &&
    date.getUTCMonth() === month - 1 &&
    date.getUTCDate() === day
  );
}

const pad = (n: number, width: number) => String(n).padStart(width, "0");

/** The calendar day `now` falls on in the local time zone (open question Q11: dates are date-only). */
export function localToday(now: Date = new Date()): LocalDate {
  return `${pad(now.getFullYear(), 4)}-${pad(now.getMonth() + 1, 2)}-${pad(now.getDate(), 2)}`;
}

/** The day `days` after `date`. */
export function addDays(date: LocalDate, days: number): LocalDate {
  const moved = utcDate(date, days);
  return `${pad(moved.getUTCFullYear(), 4)}-${pad(moved.getUTCMonth() + 1, 2)}-${pad(moved.getUTCDate(), 2)}`;
}

/** "Next 7 days" is today and the six days after it. */
export const NEXT_DAYS = 7;

const predicate = (value: Predicate_Deserialize): Filter_Deserialize => ({
  type: "predicate",
  value,
});
const not = (value: Filter_Deserialize): Filter_Deserialize => ({ type: "not", value });

function datePredicate(field: "start" | "due", date: DateFilter): Filter_Deserialize {
  return predicate({ type: field === "due" ? "due_date" : "start_date", date });
}

function dateFilter(field: "start" | "due", condition: DateCondition, today: LocalDate) {
  switch (condition.op) {
    case "before":
    case "after":
      return datePredicate(field, { type: condition.op, date: condition.date });
    case "between":
      return datePredicate(field, { type: "between", from: condition.from, to: condition.to });
    case "empty":
      return datePredicate(field, { type: "empty" });
    case "next7":
      // Wrapped in an `and` of one part, which a literal range is never written as, so that a
      // saved view reads the preset back as the preset and a literal week back as a range.
      return {
        type: "and",
        value: [
          datePredicate(field, {
            type: "between",
            from: today,
            to: addDays(today, NEXT_DAYS - 1),
          }),
        ],
      } satisfies Filter_Deserialize;
    case "overdue":
      // Strictly before today, and not in a done status: the due date of finished work is not late.
      return {
        type: "and",
        value: [
          datePredicate("due", { type: "before", date: today }),
          not(predicate({ type: "status_category", categories: ["done"] })),
        ],
      } satisfies Filter_Deserialize;
  }
}

/** The parts of an `any of these` condition that also matches the value that has no entry. */
function anyOf(parts: Filter_Deserialize[]): Filter_Deserialize | null {
  if (parts.length === 0) return null;
  return parts.length === 1 ? (parts[0] as Filter_Deserialize) : { type: "or", value: parts };
}

function isDateFilterComplete(date: DateFilter): boolean {
  switch (date.type) {
    case "before":
    case "after":
      return isLocalDate(date.date);
    case "between":
      return isLocalDate(date.from) && isLocalDate(date.to);
    case "empty":
      return true;
  }
}

/** Whether a custom field's operator names what to compare with; one that does not is not sent. */
export function isCustomOpComplete(op: CustomOp): boolean {
  switch (op.type) {
    case "is_empty":
    case "checkbox":
      return true;
    case "text":
      return op.value.trim() !== "";
    case "number":
      return typeof op.value === "number" && Number.isFinite(op.value);
    case "date":
      return isDateFilterComplete(op.date);
    case "options":
      return op.options.length > 0;
    case "people":
      return op.people.length > 0;
  }
}

/** Whether a condition names something to filter by; one that does not is not sent. */
export function isComplete(condition: Condition): boolean {
  switch (condition.field) {
    case "custom":
      return isCustomOpComplete(condition.op);
    case "status":
    case "category":
    case "kind":
      return condition.is.length > 0;
    case "assignee":
      return condition.is.length > 0 || condition.unassigned === true;
    case "priority":
      return condition.is.length > 0 || condition.none === true;
    case "start":
    case "due":
      return true;
    case "title":
      return condition.contains.trim() !== "";
  }
}

/** The filter of one condition, `null` for one that is not complete. */
export function conditionFilter(condition: Condition, today: LocalDate): Filter_Deserialize | null {
  if (!isComplete(condition)) return null;
  let filter: Filter_Deserialize | null;
  switch (condition.field) {
    case "status":
      filter = predicate({ type: "status", statuses: condition.is });
      break;
    case "category":
      filter = predicate({ type: "status_category", categories: condition.is });
      break;
    case "kind":
      filter = predicate({ type: "kind", kinds: condition.is });
      break;
    case "assignee":
      filter = anyOf([
        ...(condition.is.length > 0 ? [predicate({ type: "assignee", people: condition.is })] : []),
        ...(condition.unassigned ? [predicate({ type: "unassigned" })] : []),
      ]);
      break;
    case "priority":
      filter = anyOf([
        ...(condition.is.length > 0
          ? [predicate({ type: "priority", priorities: condition.is })]
          : []),
        ...(condition.none ? [predicate({ type: "no_priority" })] : []),
      ]);
      break;
    case "start":
    case "due":
      filter = dateFilter(condition.field, condition.date, today);
      break;
    case "title":
      filter = predicate({ type: "title", op: "contains", value: condition.contains.trim() });
      break;
    case "custom":
      filter = predicate({ type: "custom", field: condition.fieldId, op: condition.op });
      break;
  }
  if (filter === null) return null;
  return condition.not ? not(filter) : filter;
}

/** The filters of the complete conditions, in order. */
export function conditionFilters(
  conditions: readonly Condition[],
  today: LocalDate,
): Filter_Deserialize[] {
  const filters: Filter_Deserialize[] = [];
  for (const condition of conditions) {
    const filter = conditionFilter(condition, today);
    if (filter) filters.push(filter);
  }
  return filters;
}

/**
 * What a list or a board asks the core for: the epics, tasks and subtasks of the project, then
 * `extras` (a board column's status, a list group's value), then the bar's conditions, all AND-ed
 * in one flat `and`.
 */
export function itemsFilter(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
  extras: readonly Filter_Deserialize[] = [],
): Filter_Deserialize {
  return {
    type: "and",
    value: [
      predicate({ type: "project", projects: [projectId] }),
      predicate({ type: "kind", kinds: [...ITEM_KINDS] }),
      ...extras,
      ...conditionFilters(conditions, today),
    ],
  };
}

export function countNodes(filter: Filter_Deserialize): number {
  switch (filter.type) {
    case "and":
    case "or":
      return 1 + filter.value.reduce((sum, inner) => sum + countNodes(inner), 0);
    case "not":
      return 1 + countNodes(filter.value);
    case "predicate":
      return 1;
  }
}

export function depthOf(filter: Filter_Deserialize): number {
  switch (filter.type) {
    case "and":
    case "or":
      return 1 + Math.max(0, ...filter.value.map(depthOf));
    case "not":
      return 1 + depthOf(filter.value);
    case "predicate":
      return 1;
  }
}

/**
 * What the views other than the calendar add to the merged filter, as room in the limits: the
 * costliest extra of any of them, which is the dated filter of the Gantt chart and the calendar's
 * counts (an `or` of two `not` predicates, five nodes and three levels). A list group, a board
 * column and the hidden-item check add at most two nodes, so all of them fit in it.
 */
const VIEW_EXTRAS: readonly Filter_Deserialize[] = [
  { type: "or", value: [not(predicate({ type: "unassigned" })), not(predicate({ type: "unassigned" }))] },
];

/**
 * Whether the conditions, merged with the project, the kinds and `extras` (what a view adds,
 * `VIEW_EXTRAS` by default), stay within the core's limits on a filter. The calendar passes its
 * range's overlap, which is costlier than what the other views add.
 */
export function fitsLimits(
  conditions: readonly Condition[],
  extras: readonly Filter_Deserialize[] = VIEW_EXTRAS,
): boolean {
  const merged = itemsFilter("project", conditions, "2000-01-01", extras);
  return countNodes(merged) <= MAX_FILTER_NODES && depthOf(merged) <= MAX_FILTER_DEPTH;
}

/** Whether another condition of this shape can be offered without the merged filter outgrowing the limits. */
export function canAdd(
  conditions: readonly Condition[],
  extras: readonly Filter_Deserialize[] = VIEW_EXTRAS,
): boolean {
  // The costliest condition is the overdue preset under a `not`: and, not, and, predicate, not, predicate.
  const worst: Condition = { field: "due", not: true, date: { op: "overdue" } };
  return fitsLimits([...conditions, worst], extras);
}

/**
 * The conditions that fit the limits: the first ones, in order, up to the one that would not. What
 * is read from a URL or a saved view is cut with the default `extras`, so every condition the
 * list, the board and the Gantt chart accept is kept.
 */
export function withinLimits(
  conditions: readonly Condition[],
  extras: readonly Filter_Deserialize[] = VIEW_EXTRAS,
): Condition[] {
  const kept: Condition[] = [];
  for (const condition of conditions) {
    if (!fitsLimits([...kept, condition], extras)) break;
    kept.push(condition);
  }
  return kept;
}
