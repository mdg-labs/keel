import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type { NodeId } from "@/lib/bindings.gen";

export const PAGE_SIZE = 50;

/**
 * What the board is drawn from: the live statuses of the project's workflow in display order, one
 * per column, the workflow's allow-list of transitions (`null` for none: every move is allowed),
 * and the people the cards name their assignees by. `hasWorkflow` is false when the project has
 * none.
 */
export function useBoardColumns(projectId: NodeId) {
  const lookups = useDetailLookups(projectId);
  return {
    isPending: lookups.isPending,
    error: lookups.error,
    refetch: lookups.refetch,
    hasWorkflow: lookups.workflow !== null,
    columns: lookups.statuses,
    transitions: lookups.workflow?.transitions ?? null,
    people: lookups.people,
  };
}
