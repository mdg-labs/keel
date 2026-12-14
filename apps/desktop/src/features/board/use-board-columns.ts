import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type { NodeId } from "@/lib/bindings.gen";

export const PAGE_SIZE = 50;

/**
 * What the board is drawn from: the live statuses of the project's workflow in display order, one
 * per column, and the people the cards name their assignees by. `workflow` is `null` when the
 * project has none.
 */
export function useBoardColumns(projectId: NodeId) {
  const lookups = useDetailLookups(projectId);
  return {
    isPending: lookups.isPending,
    error: lookups.error,
    refetch: lookups.refetch,
    hasWorkflow: lookups.workflow !== null,
    columns: lookups.statuses,
    people: lookups.people,
  };
}
