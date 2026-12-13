import { useMemo } from "react";
import type { FieldDef_Serialize, FieldOption_Serialize, FieldType } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

export const FIELD_TYPES: readonly { value: FieldType; label: string }[] = [
  { value: "text", label: "Text" },
  { value: "number", label: "Number" },
  { value: "date", label: "Date" },
  { value: "single_select", label: "Single select" },
  { value: "multi_select", label: "Multi select" },
  { value: "person", label: "Person" },
  { value: "checkbox", label: "Checkbox" },
  { value: "url", label: "URL" },
];

export function typeLabel(type: FieldType): string {
  return FIELD_TYPES.find((candidate) => candidate.value === type)?.label ?? type;
}

/** Whether a field of this type has options, as the core decides (`FieldType::has_options`). */
export function hasOptions(type: FieldType): boolean {
  return type === "single_select" || type === "multi_select";
}

/** The options of a field that are not deleted, in display order. */
export function liveOptions(field: FieldDef_Serialize): FieldOption_Serialize[] {
  return field.options
    .filter((option) => !option.tombstone)
    .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0));
}

/** The fields of the workspace: the live ones, and the deleted ones that can be restored. */
export function useFieldData(): {
  isPending: boolean;
  error: CoreError | null;
  refetch: () => void;
  live: FieldDef_Serialize[];
  deleted: FieldDef_Serialize[];
} {
  const fields = useCoreQuery({ type: "list_fields", include_deleted: true }, "fields");
  const live = useMemo(
    () => (fields.data ?? []).filter((field) => !field.tombstone),
    [fields.data],
  );
  const deleted = useMemo(
    () => (fields.data ?? []).filter((field) => field.tombstone),
    [fields.data],
  );
  return {
    isPending: fields.isPending,
    error: fields.error,
    refetch: () => void fields.refetch(),
    live,
    deleted,
  };
}
