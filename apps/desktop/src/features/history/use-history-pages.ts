import { type InfiniteData, useInfiniteQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import type {
  HistoryEntry_Serialize,
  HistoryPage_Serialize,
  Query_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";

export const HISTORY_PAGE_SIZE = 25;

/** One entry is one commit's effect on one entity: the commit and the entity name it. */
export function entryKey(entry: HistoryEntry_Serialize): string {
  const { peer, counter } = entry.change;
  return `${peer}:${counter}:${entry.entity.type}:${"id" in entry.entity ? entry.entity.id : ""}`;
}

/**
 * The entries of a `history` (or `activity`) query, newest first, a page at a time:
 * `fetchNextPage` appends the page after the loaded ones. The key holds the whole query, so
 * `core-changed` refetches the loaded pages like any core query (`core-events.ts`). An entry a
 * change moved onto two pages is listed once.
 */
export function useHistoryPages(
  question: Extract<Query_Deserialize, { type: "history" | "activity" }>,
  limit: number = HISTORY_PAGE_SIZE,
) {
  const pages = useInfiniteQuery<
    HistoryPage_Serialize,
    CoreError,
    InfiniteData<HistoryPage_Serialize, number>,
    readonly unknown[],
    number
  >({
    queryKey: [CORE_QUERY_KEY, question, "pages", limit],
    initialPageParam: 0,
    queryFn: ({ pageParam }) =>
      ask({ ...question, page: { limit, offset: pageParam } } as Query_Deserialize, "history"),
    getNextPageParam: (last, all) => {
      const loaded = all.reduce((count, page) => count + page.entries.length, 0);
      return last.entries.length === 0 || loaded >= last.total ? undefined : loaded;
    },
  });

  const entries = useMemo(() => {
    const seen = new Set<string>();
    const unique: HistoryEntry_Serialize[] = [];
    for (const page of pages.data?.pages ?? []) {
      for (const entry of page.entries) {
        const key = entryKey(entry);
        if (seen.has(key)) continue;
        seen.add(key);
        unique.push(entry);
      }
    }
    return unique;
  }, [pages.data]);
  const total = pages.data?.pages.at(-1)?.total ?? 0;

  return { ...pages, entries, total };
}
