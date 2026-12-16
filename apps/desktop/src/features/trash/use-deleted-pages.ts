import { type InfiniteData, useInfiniteQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import type {
  Filter_Deserialize,
  ItemPage_Serialize,
  ItemRow_Serialize,
  Query_Deserialize,
  SortSpec_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";

export const TRASH_PAGE_SIZE = 50;

/** The epics, tasks and subtasks that carry a tombstone; a deleted project is listed elsewhere. */
const DELETED_ITEMS: Filter_Deserialize = {
  type: "and",
  value: [
    { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
    { type: "predicate", value: { type: "deleted", deleted: true } },
  ],
};

/** The most recently deleted first: a delete does not touch an item's last change, so that is no stand-in for it. */
const NEWEST_FIRST: SortSpec_Deserialize[] = [{ key: { type: "deleted_at" }, direction: "descending" }];

/**
 * The deleted items of the workspace, newest first, a page at a time: `fetchNextPage` appends the
 * page after the loaded ones. The cache key starts with the query, so `core-changed` refetches the
 * loaded pages like any core query (`core-events.ts`). A row a change moved onto two pages is
 * listed once.
 */
export function useDeletedPages(limit: number) {
  const query: Query_Deserialize = {
    type: "items",
    filter: DELETED_ITEMS,
    sort: NEWEST_FIRST,
    include_deleted: true,
  };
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
