import type { FieldDef_Serialize, NodeId } from "@/lib/bindings.gen";
import { ask } from "@/lib/core";

/** What a form holds for one field while it is filled in. */
export type FieldInput = string | number | boolean | string[] | null;

/** The live required fields of a project: the ones an item cannot be created without. */
export function requiredOf(fields: readonly FieldDef_Serialize[]): FieldDef_Serialize[] {
  return fields.filter((field) => field.required && !field.tombstone);
}

/**
 * Reads the required fields of a project from the core, not from a cache: a quick add decides
 * what to do by them, and a field that became required a moment ago has to count. A failed read
 * rejects.
 */
export async function readRequiredFields(project: NodeId): Promise<FieldDef_Serialize[]> {
  return requiredOf(await ask({ type: "list_fields", project }, "fields"));
}

/** The value a field starts with in a form: a checkbox is `false`, which is a value. */
export function startingInput(field: FieldDef_Serialize): FieldInput {
  switch (field.field_type) {
    case "text":
    case "url":
      return "";
    case "multi_select":
      return [];
    case "checkbox":
      return false;
    default:
      return null;
  }
}

/** Whether the form holds nothing for a field, as the core counts a value as none. */
export function isMissing(input: FieldInput | undefined): boolean {
  if (input === undefined || input === null) return true;
  if (typeof input === "string") return input.trim() === "";
  if (Array.isArray(input)) return input.length === 0;
  return false;
}

/**
 * The part of a form a refusal of the core is about, read from its message: the title, the parent,
 * or a custom field the message names by ID. `null` for anything else, which the form shows as a
 * whole.
 */
export function refusedField(message: string, fieldIds: readonly string[]): string | null {
  const named = fieldIds.find((id) => message.includes(id));
  if (named) return named;
  if (/\btitle\b/i.test(message)) return "title";
  if (/placed under|ancestor|\bparent\b/i.test(message)) return "parent";
  return null;
}
