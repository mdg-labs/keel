import { useMemo } from "react";
import type { FieldDef_Serialize, NodeId } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import type { CustomFieldLookup } from "./ops";

/**
 * The live custom fields enabled for a project, for the filter bar and the sort menu. A failed
 * read is `error`, never an empty list: the built-in conditions and keys stay usable either way.
 */
export function useProjectFields(projectId: NodeId): {
  lookup: CustomFieldLookup;
  /** The fields in the order the core lists them. */
  list: readonly FieldDef_Serialize[];
} {
  const fields = useCoreQuery(
    { type: "list_fields", project: projectId, include_deleted: false },
    "fields",
  );
  const data = fields.data;
  return useMemo(() => {
    if (fields.error) return { lookup: { status: "error" }, list: [] };
    if (!data) return { lookup: { status: "loading" }, list: [] };
    const live = data.filter((field) => !field.tombstone);
    return {
      lookup: { status: "ready", byId: new Map(live.map((field) => [field.id, field])) },
      list: live,
    };
  }, [data, fields.error]);
}
