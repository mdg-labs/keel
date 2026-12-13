import { type InfiniteData, useInfiniteQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import type {
  Filter_Deserialize,
  ItemPage_Serialize,
  ItemRow_Serialize,
  NodeId,
  Query_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";

export const SEARCH_PAGE_SIZE = 50;

/**
 * The search for `text` over the epics, tasks and subtasks of the workspace, or of one project,
 * without a page. The text goes to the core as it is typed.
 */
export function searchQuery(text: string, projectId?: NodeId): Query_Deserialize {
  const kinds: Filter_Deserialize = {
    type: "predicate",
    value: { type: "kind", kinds: ["epic", "task", "subtask"] },
  };
  const filter: Filter_Deserialize =
    projectId === undefined
      ? { type: "and", value: [kinds] }
      : {
          type: "and",
          value: [{ type: "predicate", value: { type: "project", projects: [projectId] } }, kinds],
        };
  return { type: "search", text, filter };
}

function fetchPage(query: Query_Deserialize, limit: number, offset: number) {
  return ask({ ...query, page: { limit, offset } } as Query_Deserialize, "items");
}

/**
 * The matches of a search, best first, a page at a time: `fetchNextPage` appends the page after
 * the loaded ones. The cache key holds the whole query, so an answer is only ever shown for the
 * text and the scope it was asked for, and `core-changed` refetches the loaded pages like any
 * core query (`core-events.ts`). Nothing is asked while `enabled` is false. A row a change moved
 * onto two pages is listed once.
 */
export function useSearchPages(
  text: string,
  projectId: NodeId | undefined,
  enabled: boolean,
  limit: number = SEARCH_PAGE_SIZE,
) {
  const query = searchQuery(text, projectId);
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
