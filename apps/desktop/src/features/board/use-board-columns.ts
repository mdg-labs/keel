import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import { type Condition, itemsFilter } from "@/features/filters/ast";
import type {
  LocalDate,
  NodeId,
  SortSpec_Deserialize,
  StatusId,
} from "@/lib/bindings.gen";

export const PAGE_SIZE = 50;

/** The order of a column's cards. */
export const RANK_ORDER: SortSpec_Deserialize[] = [{ key: { type: "rank" }, direction: "ascending" }];

/**
 * The items a column shows: those of the project that match the filter bar's conditions and are
 * shown with `status`, the `status` predicate working on the shown status, so an item whose stored
 * status was deleted is in the column of its fallback.
 */
export function columnFilter(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
  status: StatusId,
) {
  return itemsFilter(projectId, conditions, today, [
    { type: "predicate", value: { type: "status", statuses: [status] } },
  ]);
}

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
