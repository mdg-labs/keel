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
 * `entry` as it is listed: without a change of a project's item counter, and `null` when it told of
 * nothing else. The core records the counter an item creation advances as a change of the project;
 * the item's own entry already says what happened, and the number tells a reader nothing
 * (`docs/design.md` 6.5).
 */
function listed(entry: HistoryEntry_Serialize): HistoryEntry_Serialize | null {
  const changes = entry.changes.filter((change) => change.field !== "next_item_number");
  if (changes.length === entry.changes.length) return entry;
  return changes.length === 0 ? null : { ...entry, changes };
}

/**
 * The entries of a `history` (or `activity`) query, newest first, a page at a time:
 * `fetchNextPage` appends the page after the loaded ones. The key holds the whole query, so
 * `core-changed` refetches the loaded pages like any core query (`core-events.ts`). An entry a
 * change moved onto two pages is listed once. `total` is the core's count less the loaded entries
 * that are not listed (`listed`), so while pages are left to load it is an upper bound.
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

  const { entries, leftOut } = useMemo(() => {
    const seen = new Set<string>();
    const unique: HistoryEntry_Serialize[] = [];
    let leftOut = 0;
    for (const page of pages.data?.pages ?? []) {
      for (const entry of page.entries) {
        const key = entryKey(entry);
        if (seen.has(key)) continue;
        seen.add(key);
        const shown = listed(entry);
        if (shown) unique.push(shown);
        else leftOut += 1;
      }
    }
    return { entries: unique, leftOut };
  }, [pages.data]);
  const total = (pages.data?.pages.at(-1)?.total ?? 0) - leftOut;

  return { ...pages, entries, total };
}
