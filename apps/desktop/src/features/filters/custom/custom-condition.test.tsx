import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import type { FieldDef_Serialize, FieldType } from "@/lib/bindings.gen";
import { field, person } from "@/test/mock-core";
import "@/styles/globals.css";
import type { CustomCondition } from "../ast";
import { CustomConditionEditor } from "./custom-condition";

afterEach(async () => {
  await cleanup();
});

const people = new Map([person("u1", "Ada Lovelace"), person("u2", "Bob Gone", true)].map((p) => [p.id, p]));

function editor(def: FieldDef_Serialize, initial?: CustomCondition) {
  const onApply = vi.fn();
  void render(<CustomConditionEditor def={def} initial={initial} onApply={onApply} people={people} />);
  return { onApply };
}

/** The operator the editor lists for a type, in order. */
const OPERATOR_NAMES: Record<FieldType, string[]> = {
  text: ["Equals", "Contains", "Is empty"],
  url: ["Equals", "Contains", "Is empty"],
  number: [
    "Equals",
    "Greater than",
    "Greater than or equal to",
    "Less than",
    "Less than or equal to",
    "Is empty",
  ],
  date: ["Before a date", "After a date", "Between two dates", "Is empty"],
  single_select: ["Is one of", "Is empty"],
  multi_select: ["Is one of", "Is empty"],
  person: ["Is one of", "Is empty"],
  checkbox: ["Is checked", "Is unchecked", "Is empty"],
};

describe("the editor of a condition on a custom field", () => {
  it("lists the operators of the field's type", async () => {
    for (const type of Object.keys(OPERATOR_NAMES) as FieldType[]) {
      editor(field("f1", "Field", type, ["Gold", "Silver"]));
      await expect.element(page.getByRole("radiogroup", { name: "Field condition" })).toBeInTheDocument();
      const names = page
        .getByRole("radio")
        .elements()
        .map((radio) => radio.closest("label")?.textContent);
      expect(names, type).toEqual(OPERATOR_NAMES[type]);
      await cleanup();
    }
  });

  it("applies a number comparison with the typed value, and not before one is typed", async () => {
    const { onApply } = editor(field("f1", "Budget", "number"));
    await expect.element(page.getByRole("button", { name: "Apply" })).toBeDisabled();
    await page.getByRole("radio", { name: "Greater than or equal to" }).click();
    await page.getByLabelText("Number").fill("12.5");
    await page.getByRole("button", { name: "Apply" }).click();
    expect(onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f1",
      op: { type: "number", op: "greater_or_equal", value: 12.5 },
    });
  });

  it("applies a text match negated", async () => {
    const { onApply } = editor(field("f1", "Client", "text"));
    await page.getByRole("radio", { name: "Contains" }).click();
    await page.getByLabelText("Text").fill("acme");
    await page.getByRole("checkbox", { name: "Negate this condition" }).click();
    await page.getByRole("button", { name: "Apply" }).click();
    expect(onApply).toHaveBeenCalledWith({
      not: true,
      field: "custom",
      fieldId: "f1",
      op: { type: "text", op: "contains", value: "acme" },
    });
  });

  it("applies a date range, the options and the people chosen, a checkbox and 'is empty'", async () => {
    const date = editor(field("f1", "Renewal", "date"));
    await page.getByRole("radio", { name: "Between two dates" }).click();
    await page.getByLabelText("From").fill("2026-05-01");
    await page.getByLabelText("To").fill("2026-05-31");
    await page.getByRole("button", { name: "Apply" }).click();
    expect(date.onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f1",
      op: { type: "date", date: { type: "between", from: "2026-05-01", to: "2026-05-31" } },
    });
    await cleanup();

    const options = editor(field("f2", "Tier", "single_select", ["Gold", "Silver"]));
    await page.getByRole("checkbox", { name: "Silver" }).click();
    await page.getByRole("button", { name: "Apply" }).click();
    expect(options.onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f2",
      op: { type: "options", options: ["f2-o2"] },
    });
    await cleanup();

    const who = editor(field("f3", "Owner", "person"));
    await expect.element(page.getByRole("checkbox", { name: "Bob Gone" })).not.toBeInTheDocument();
    await page.getByRole("checkbox", { name: "Ada Lovelace" }).click();
    await page.getByRole("button", { name: "Apply" }).click();
    expect(who.onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f3",
      op: { type: "people", people: ["u1"] },
    });
    await cleanup();

    const box = editor(field("f4", "Signed", "checkbox"));
    await page.getByRole("radio", { name: "Is unchecked" }).click();
    await page.getByRole("button", { name: "Apply" }).click();
    expect(box.onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f4",
      op: { type: "checkbox", value: false },
    });
    await cleanup();

    const empty = editor(field("f5", "Notes", "text"));
    await page.getByRole("radio", { name: "Is empty" }).click();
    await page.getByRole("button", { name: "Apply" }).click();
    expect(empty.onApply).toHaveBeenCalledWith({
      field: "custom",
      fieldId: "f5",
      op: { type: "is_empty" },
    });
  });

  it("starts from the condition it edits, and offers a chosen person who was deleted so that it can be unchecked", async () => {
    const { onApply } = editor(field("f3", "Owner", "person"), {
      not: true,
      field: "custom",
      fieldId: "f3",
      op: { type: "people", people: ["u2"] },
    });
    await expect.element(page.getByRole("radio", { name: "Is one of" })).toBeChecked();
    await expect.element(page.getByRole("checkbox", { name: "Negate this condition" })).toBeChecked();
    await expect.element(page.getByRole("checkbox", { name: "Bob Gone" })).not.toBeInTheDocument();
    const gone = page.getByRole("checkbox", { name: "deleted person" });
    await expect.element(gone).toBeChecked();
    await gone.click();
    await expect.element(page.getByRole("button", { name: "Apply" })).toBeDisabled();
    expect(onApply).not.toHaveBeenCalled();
  });
});
