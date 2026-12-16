import type {
  Compare,
  CustomOp,
  FieldDef_Serialize,
  FieldId,
  FieldType,
  OptionId,
  PersonId,
} from "@/lib/bindings.gen";
import { type CustomCondition, isCustomOpComplete } from "../ast";

/** The project's custom fields as the filter bar and the sort menu read them. */
export type CustomFieldLookup =
  | { status: "loading" }
  | { status: "error" }
  | { status: "ready"; byId: ReadonlyMap<FieldId, FieldDef_Serialize> };

/** What the editor of a custom field's condition offers: one operator of the core's `CustomOp`, chosen by name. */
export type Operator =
  | "text_equals"
  | "text_contains"
  | "number_equals"
  | "number_greater"
  | "number_greater_or_equal"
  | "number_less"
  | "number_less_or_equal"
  | "date_before"
  | "date_after"
  | "date_between"
  | "options"
  | "people"
  | "checked"
  | "unchecked"
  | "is_empty";

const TEXT: readonly Operator[] = ["text_equals", "text_contains", "is_empty"];
const OPTIONS: readonly Operator[] = ["options", "is_empty"];

/** The operators of each field type, in the order the editor lists them. Every type also offers "is empty". */
export const OPERATORS: Record<FieldType, readonly Operator[]> = {
  text: TEXT,
  url: TEXT,
  number: [
    "number_equals",
    "number_greater",
    "number_greater_or_equal",
    "number_less",
    "number_less_or_equal",
    "is_empty",
  ],
  date: ["date_before", "date_after", "date_between", "is_empty"],
  single_select: OPTIONS,
  multi_select: OPTIONS,
  person: ["people", "is_empty"],
  checkbox: ["checked", "unchecked", "is_empty"],
};

export const OPERATOR_LABELS: Record<Operator, string> = {
  text_equals: "Equals",
  text_contains: "Contains",
  number_equals: "Equals",
  number_greater: "Greater than",
  number_greater_or_equal: "Greater than or equal to",
  number_less: "Less than",
  number_less_or_equal: "Less than or equal to",
  date_before: "Before a date",
  date_after: "After a date",
  date_between: "Between two dates",
  options: "Is one of",
  people: "Is one of",
  checked: "Is checked",
  unchecked: "Is unchecked",
  is_empty: "Is empty",
};

const COMPARES: Partial<Record<Operator, Compare>> = {
  number_equals: "equals",
  number_greater: "greater",
  number_greater_or_equal: "greater_or_equal",
  number_less: "less",
  number_less_or_equal: "less_or_equal",
};

/** The values an operator is built from; the editor holds one of these as it is typed. */
export type OperatorInput = {
  text: string;
  number: string;
  date: string;
  from: string;
  to: string;
  options: readonly OptionId[];
  people: readonly PersonId[];
};

export const EMPTY_INPUT: OperatorInput = {
  text: "",
  number: "",
  date: "",
  from: "",
  to: "",
  options: [],
  people: [],
};

/** The `CustomOp` an operator and its values stand for, `null` while a value it needs is missing. */
export function buildOp(operator: Operator, input: OperatorInput): CustomOp | null {
  let op: CustomOp;
  switch (operator) {
    case "is_empty":
      return { type: "is_empty" };
    case "text_equals":
    case "text_contains":
      op = {
        type: "text",
        op: operator === "text_equals" ? "equals" : "contains",
        // As typed: the core keeps a text value's whitespace and compares it exactly, so trimming
        // would select a different value. Blank input is no condition (`isCustomOpComplete`).
        value: input.text,
      };
      break;
    case "number_equals":
    case "number_greater":
    case "number_greater_or_equal":
    case "number_less":
    case "number_less_or_equal":
      op = {
        type: "number",
        op: COMPARES[operator] as Compare,
        value: input.number.trim() === "" ? null : Number(input.number),
      };
      break;
    case "date_before":
      op = { type: "date", date: { type: "before", date: input.date } };
      break;
    case "date_after":
      op = { type: "date", date: { type: "after", date: input.date } };
      break;
    case "date_between":
      op = { type: "date", date: { type: "between", from: input.from, to: input.to } };
      break;
    case "options":
      op = { type: "options", options: [...input.options] };
      break;
    case "people":
      op = { type: "people", people: [...input.people] };
      break;
    case "checked":
    case "unchecked":
      return { type: "checkbox", value: operator === "checked" };
  }
  return isCustomOpComplete(op) ? op : null;
}

const DATE_OPERATORS = {
  before: "date_before",
  after: "date_after",
  between: "date_between",
  empty: "is_empty",
} as const satisfies Record<string, Operator>;

/** The operator of a `CustomOp`: the inverse of `buildOp`. */
export function operatorOf(op: CustomOp): Operator {
  switch (op.type) {
    case "is_empty":
      return "is_empty";
    case "text":
      return op.op === "equals" ? "text_equals" : "text_contains";
    case "number":
      return (
        (Object.keys(COMPARES) as Operator[]).find((candidate) => COMPARES[candidate] === op.op) ??
        "number_equals"
      );
    case "date":
      return DATE_OPERATORS[op.date.type];
    case "options":
      return "options";
    case "people":
      return "people";
    case "checkbox":
      return op.value ? "checked" : "unchecked";
  }
}

/** The values of a `CustomOp`, to start the editor from. */
export function inputOf(op: CustomOp): OperatorInput {
  switch (op.type) {
    case "text":
      return { ...EMPTY_INPUT, text: op.value };
    case "number":
      return { ...EMPTY_INPUT, number: op.value === null ? "" : String(op.value) };
    case "date":
      if (op.date.type === "between") return { ...EMPTY_INPUT, from: op.date.from, to: op.date.to };
      return op.date.type === "empty" ? EMPTY_INPUT : { ...EMPTY_INPUT, date: op.date.date };
    case "options":
      return { ...EMPTY_INPUT, options: op.options };
    case "people":
      return { ...EMPTY_INPUT, people: op.people };
    case "is_empty":
    case "checkbox":
      return EMPTY_INPUT;
  }
}

/**
 * Whether the operator can match a field of `type`: the rule of `CustomOp::fits` in the core.
 * One that does not fit matches no node, except "is empty", which fits every type.
 */
export function opFits(op: CustomOp, type: FieldType): boolean {
  switch (op.type) {
    case "is_empty":
      return true;
    case "text":
      return type === "text" || type === "url";
    case "number":
      return type === "number";
    case "date":
      return type === "date";
    case "options":
      return type === "single_select" || type === "multi_select";
    case "people":
      return type === "person";
    case "checkbox":
      return type === "checkbox";
  }
}

/** What the project's fields say about a custom condition. */
export type Availability =
  | { status: "ready"; def: FieldDef_Serialize }
  /** The field is deleted or not enabled for the project, or its type no longer fits the operator. */
  | { status: "stale" }
  /** The fields are not known (yet): nothing can be said about the condition. */
  | { status: "unknown" };

export function availability(condition: CustomCondition, fields: CustomFieldLookup): Availability {
  if (fields.status !== "ready") return { status: "unknown" };
  const def = fields.byId.get(condition.fieldId);
  if (!def || !opFits(condition.op, def.field_type)) return { status: "stale" };
  return { status: "ready", def };
}

/** The types the core can sort by: a multi select and a person field have no order. */
export function isSortable(type: FieldType): boolean {
  return type !== "multi_select" && type !== "person";
}
