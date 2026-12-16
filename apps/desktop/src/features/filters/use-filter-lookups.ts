import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type { NodeId } from "@/lib/bindings.gen";
import { useProjectFields } from "./custom/use-project-fields";

/**
 * What the filter bar describes and offers its conditions from: the project's workflow and
 * people (`error` and `isPending` are theirs; the bar is unusable without them) and its custom
 * fields (`fields` for describing a condition, `customFields` for the menu), whose failure leaves
 * the built-in conditions as they are.
 */
export function useFilterLookups(projectId: NodeId) {
  const detail = useDetailLookups(projectId);
  const { lookup, list } = useProjectFields(projectId);
  return { ...detail, fields: lookup, customFields: list };
}
