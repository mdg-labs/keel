import { type InfiniteData, useInfiniteQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type {
  ItemPage_Serialize,
  ItemRow_Serialize,
  NodeId,
  Query_Deserialize,
  StatusId,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";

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

/**
 * The epics, tasks and subtasks of a project shown in one status, in rank order. The `status`
 * predicate works on the shown status, so an item whose stored status was deleted is in the column
 * of its fallback.
 */
function columnQuery(projectId: NodeId, status: StatusId): Query_Deserialize {
  return {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [projectId] } },
        { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
        { type: "predicate", value: { type: "status", statuses: [status] } },
      ],
    },
    sort: [{ key: { type: "rank" }, direction: "ascending" }],
  };
}

/**
 * The cards of one column, a page at a time: `fetchNextPage` appends the page after the loaded
 * ones. The cache key starts with the query, so `core-changed` refetches the loaded pages like any
 * core query (`core-events.ts`). A row a change moved onto two pages is listed once.
 */
export function useColumnPages(projectId: NodeId, status: StatusId, limit: number) {
  const query = columnQuery(projectId, status);
  const pages = useInfiniteQuery<
    ItemPage_Serialize,
    CoreError,
    InfiniteData<ItemPage_Serialize, number>,
    readonly unknown[],
    number
  >({
    queryKey: [CORE_QUERY_KEY, query, "pages", limit],
    initialPageParam: 0,
    queryFn: ({ pageParam }) =>
      ask({ ...query, page: { limit, offset: pageParam } } as Query_Deserialize, "items"),
    getNextPageParam: (last, all) => {
      const loaded = all.reduce((count, page) => count + page.rows.length, 0);
      return last.rows.length === 0 || loaded >= last.total ? undefined : loaded;
    },
  });

  const rows = useMemo(() => {
    const seen = new Set<string>();
    const unique: ItemRow_Serialize[] = [];
    for (const page of pages.data?.pages ?? []) {
      for (const row of page.rows) {
        if (seen.has(row.node.id)) continue;
        seen.add(row.node.id);
        unique.push(row);
      }
    }
    return unique;
  }, [pages.data]);
  const total = pages.data?.pages.at(-1)?.total ?? 0;

  return { ...pages, rows, total };
}
