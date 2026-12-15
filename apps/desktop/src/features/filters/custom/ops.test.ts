import { describe, expect, it } from "vitest";
import type { CustomOp, FieldDef_Serialize, FieldType } from "@/lib/bindings.gen";
import { type Condition, type CustomCondition, conditionFilter, isComplete } from "../ast";
import { describeCondition, FIELD_UNAVAILABLE, FIELD_UNKNOWN } from "../describe";
import {
  availability,
  buildOp,
  type CustomFieldLookup,
  EMPTY_INPUT,
  inputOf,
  isSortable,
  OPERATORS,
  type Operator,
  type OperatorInput,
  operatorOf,
  opFits,
} from "./ops";

const TODAY = "2026-12-13";

const FIELD_TYPES: FieldType[] = [
  "text",
  "number",
  "date",
  "single_select",
  "multi_select",
  "person",
  "checkbox",
  "url",
];

/** The values that make every operator complete. */
const FILLED: OperatorInput = {
  text: "acme",
  number: "2.5",
  date: "2026-05-01",
  from: "2026-05-01",
  to: "2026-05-31",
  options: ["o1", "o2"],
  people: ["u1"],
};

/** The `CustomOp` each operator builds from `FILLED`. */
const EXPECTED: Record<Operator, CustomOp> = {
  text_equals: { type: "text", op: "equals", value: "acme" },
  text_contains: { type: "text", op: "contains", value: "acme" },
  number_equals: { type: "number", op: "equals", value: 2.5 },
  number_greater: { type: "number", op: "greater", value: 2.5 },
  number_greater_or_equal: { type: "number", op: "greater_or_equal", value: 2.5 },
  number_less: { type: "number", op: "less", value: 2.5 },
  number_less_or_equal: { type: "number", op: "less_or_equal", value: 2.5 },
  date_before: { type: "date", date: { type: "before", date: "2026-05-01" } },
  date_after: { type: "date", date: { type: "after", date: "2026-05-01" } },
  date_between: { type: "date", date: { type: "between", from: "2026-05-01", to: "2026-05-31" } },
  options: { type: "options", options: ["o1", "o2"] },
  people: { type: "people", people: ["u1"] },
  checked: { type: "checkbox", value: true },
  unchecked: { type: "checkbox", value: false },
  is_empty: { type: "is_empty" },
};

/** The operators each type offers, as the item names them. */
const OFFERED: Record<FieldType, Operator[]> = {
  text: ["text_equals", "text_contains", "is_empty"],
  url: ["text_equals", "text_contains", "is_empty"],
  number: [
    "number_equals",
    "number_greater",
    "number_greater_or_equal",
    "number_less",
    "number_less_or_equal",
    "is_empty",
  ],
  date: ["date_before", "date_after", "date_between", "is_empty"],
  single_select: ["options", "is_empty"],
  multi_select: ["options", "is_empty"],
  person: ["people", "is_empty"],
  checkbox: ["checked", "unchecked", "is_empty"],
};

const def = (id: string, name: string, type: FieldType): FieldDef_Serialize =>
  ({ id, name, field_type: type, options: [{ id: "o1", name: "Gold", rank: "1", tombstone: null }] }) as FieldDef_Serialize;

describe("the operators of a custom field type", () => {
  it("are the ones the item names, for every field type", () => {
    for (const type of FIELD_TYPES) expect(OPERATORS[type]).toEqual(OFFERED[type]);
  });

  it("build an operator the core's `CustomOp::fits` accepts for the type", () => {
    for (const type of FIELD_TYPES) {
      for (const operator of OPERATORS[type]) {
        const op = buildOp(operator, FILLED);
        expect(op, `${type} ${operator}`).toEqual(EXPECTED[operator]);
        expect(opFits(op as CustomOp, type), `${type} ${operator}`).toBe(true);
      }
    }
  });

  it("build the Predicate::Custom of the field, and no other operator fits the type", () => {
    for (const type of FIELD_TYPES) {
      for (const operator of OPERATORS[type]) {
        const condition: Condition = {
          field: "custom",
          fieldId: "f1",
          op: buildOp(operator, FILLED) as CustomOp,
        };
        expect(conditionFilter(condition, TODAY)).toEqual({
          type: "predicate",
          value: { type: "custom", field: "f1", op: EXPECTED[operator] },
        });
      }
      for (const operator of Object.keys(EXPECTED) as Operator[]) {
        if (OPERATORS[type].includes(operator)) continue;
        expect(opFits(EXPECTED[operator], type), `${type} ${operator}`).toBe(false);
      }
    }
  });

  it("negate through `not`", () => {
    const condition: Condition = {
      not: true,
      field: "custom",
      fieldId: "f1",
      op: { type: "checkbox", value: true },
    };
    expect(conditionFilter(condition, TODAY)).toEqual({
      type: "not",
      value: {
        type: "predicate",
        value: { type: "custom", field: "f1", op: { type: "checkbox", value: true } },
      },
    });
  });

  it("are read back from the operator they built", () => {
    for (const operator of Object.keys(EXPECTED) as Operator[]) {
      const op = EXPECTED[operator];
      expect(operatorOf(op)).toBe(operator);
      expect(buildOp(operator, inputOf(op))).toEqual(op);
    }
    expect(operatorOf({ type: "date", date: { type: "empty" } })).toBe("is_empty");
  });

  it("keep the whitespace of a text value, as the core compares it as typed", () => {
    for (const operator of ["text_equals", "text_contains"] as const) {
      const op = buildOp(operator, { ...FILLED, text: " acme " });
      expect(op, operator).toEqual({ type: "text", op: operator === "text_equals" ? "equals" : "contains", value: " acme " });
      expect(buildOp(operator, inputOf(op as CustomOp)), operator).toEqual(op);
    }
  });

  it("build nothing while a value they need is missing", () => {
    const needing: Operator[] = [
      "text_equals",
      "text_contains",
      "number_equals",
      "number_less",
      "date_before",
      "date_after",
      "date_between",
      "options",
      "people",
    ];
    for (const operator of needing) {
      expect(buildOp(operator, EMPTY_INPUT), operator).toBeNull();
    }
    expect(buildOp("text_contains", { ...FILLED, text: "   " })).toBeNull();
    expect(buildOp("number_equals", { ...FILLED, number: "abc" })).toBeNull();
    expect(buildOp("number_equals", { ...FILLED, number: "Infinity" })).toBeNull();
    expect(buildOp("date_before", { ...FILLED, date: "2026-02-30" })).toBeNull();
    expect(buildOp("date_between", { ...FILLED, to: "" })).toBeNull();
    expect(buildOp("checked", EMPTY_INPUT)).toEqual({ type: "checkbox", value: true });
    expect(buildOp("is_empty", EMPTY_INPUT)).toEqual({ type: "is_empty" });
  });

  it("are only sent complete", () => {
    expect(isComplete({ field: "custom", fieldId: "f1", op: { type: "options", options: [] } })).toBe(false);
    expect(
      conditionFilter({ field: "custom", fieldId: "f1", op: { type: "options", options: [] } }, TODAY),
    ).toBeNull();
  });
});

describe("the sort keys of a custom field type", () => {
  it("leave out the types the core cannot order", () => {
    expect(FIELD_TYPES.filter(isSortable)).toEqual([
      "text",
      "number",
      "date",
      "single_select",
      "checkbox",
      "url",
    ]);
  });
});

describe("a condition on a custom field against the project's fields", () => {
  const ready = (...fields: FieldDef_Serialize[]): CustomFieldLookup => ({
    status: "ready",
    byId: new Map(fields.map((field) => [field.id, field])),
  });
  const lookups = (fields: CustomFieldLookup) => ({ statuses: [], people: new Map(), fields });
  const text: CustomCondition = {
    field: "custom",
    fieldId: "f1",
    op: { type: "text", op: "contains", value: "acme" },
  };

  it("is described with the field's name", () => {
    const fields = ready(def("f1", "Client", "text"));
    expect(describeCondition(text, lookups(fields))).toBe("Client contains “acme”");
    expect(describeCondition({ ...text, not: true }, lookups(fields))).toBe(
      "Client does not contain “acme”",
    );
  });

  it("is stale for a field that is gone or whose type no longer fits the operator", () => {
    expect(availability(text, ready())).toEqual({ status: "stale" });
    expect(availability(text, ready(def("f1", "Client", "number")))).toEqual({
      status: "stale",
    });
    expect(describeCondition(text, lookups(ready(def("f1", "Client", "number"))))).toBe(
      FIELD_UNAVAILABLE,
    );
  });

  it("is not stale for 'is empty', which fits every type", () => {
    const empty: Condition = { field: "custom", fieldId: "f1", op: { type: "is_empty" } };
    expect(describeCondition(empty, lookups(ready(def("f1", "Client", "number"))))).toBe(
      "Client is empty",
    );
  });

  it("is only unknown while the fields are not loaded", () => {
    for (const status of ["loading", "error"] as const) {
      expect(availability(text, { status })).toEqual({ status: "unknown" });
      expect(describeCondition(text, lookups({ status }))).toBe(FIELD_UNKNOWN);
    }
  });
});
