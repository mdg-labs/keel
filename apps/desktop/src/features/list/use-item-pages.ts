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

export const PAGE_SIZE = 100;

function fetchPage(query: Query_Deserialize, limit: number, offset: number) {
  return ask({ ...query, page: { limit, offset } } as Query_Deserialize, "items");
}

/**
 * The items `filter` matches in the order of `sort`, a page at a time: `fetchNextPage` appends the
 * page after the loaded ones. The list, each group of a grouped list and each column of the board
 * read through it.
 * The cache key starts with the query, so `core-changed` refetches the loaded pages like any core
 * query (`core-events.ts`). A row a change moved onto two pages is listed once.
 */
export function useItemPages(
  filter: Filter_Deserialize,
  sort: readonly SortSpec_Deserialize[],
  limit: number,
  enabled = true,
) {
  const query: Query_Deserialize = { type: "items", filter, sort: [...sort] };
  const pages = useInfiniteQuery<
    ItemPage_Serialize,
    CoreError,
    InfiniteData<ItemPage_Serialize, number>,
    readonly unknown[],
    number
  >({
    queryKey: [CORE_QUERY_KEY, query, "pages", limit],
    enabled,
    initialPageParam: 0,
    queryFn: ({ pageParam }) => fetchPage(query, limit, pageParam),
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
