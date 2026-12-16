import { type UseQueryResult, useQueries, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import type { FieldId, Marker, NodeId, Query_Deserialize } from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY, coreQueryKey } from "@/lib/query-client";

/** What the core marks on one item: a place its kind does not fit, required fields without a value. */
export type ItemMarkers = {
  misplaced: boolean;
  /** The required fields the item has no value for, in field ID order. */
  missing: readonly FieldId[];
};

/** The markers of a view that has read none. */
export const NO_MARKERS: ReadonlyMap<NodeId, ItemMarkers> = new Map();

/** The markers of items by item ID, and why a page of them could not be read. */
export type ItemMarkersRead = {
  byItem: ReadonlyMap<NodeId, ItemMarkers>;
  /** The error of a page that failed, whose items have no entry; the pages that were read still count. */
  error: CoreError | null;
};

/**
 * Folds the answers of the pages into the markers of each item; a page that has none yet, or whose
 * last read failed, adds none.
 */
function combineMarkers(results: UseQueryResult<Marker[], Error>[]): ItemMarkersRead {
  const byItem = new Map<NodeId, ItemMarkers>();
  let error: CoreError | null = null;
  const entry = (id: NodeId) => {
    let held = byItem.get(id);
    if (!held) {
      held = { misplaced: false, missing: [] };
      byItem.set(id, held);
    }
    return held;
  };
  for (const result of results) {
    if (result.isError) {
      // A failed refresh keeps the answer it had before, which may no longer be true: the page
      // is reported as unread, not as it was.
      error ??= result.error as CoreError;
      continue;
    }
    for (const marker of result.data ?? []) {
      if (marker.type === "misplaced") entry(marker.node).misplaced = true;
      if (marker.type === "incomplete") entry(marker.item).missing = marker.fields;
    }
  }
  return { byItem: byItem.size === 0 ? NO_MARKERS : byItem, error };
}

/**
 * The `misplaced` and `incomplete` markers of the items a view shows, one request per page of
 * items: `pages` are the IDs of each loaded page. A page's request is keyed by its IDs, so it is
 * not asked again when another page loads, and `core-changed` refetches it like any core query
 * (`lib/core-events.ts`). While a page's markers load, or when they could not be read, its items
 * have no entry; a failed read has `error`, which is not the same as "no marker".
 */
export function useItemMarkers(pages: readonly (readonly NodeId[])[]) {
  const client = useQueryClient();
  const read = useQueries({
    queries: pages
      .filter((ids) => ids.length > 0)
      .map((ids) => {
        const question: Query_Deserialize = { type: "markers", nodes: [...ids] };
        return {
          queryKey: coreQueryKey(question),
          queryFn: () => ask(question, "markers"),
        };
      }),
    combine: combineMarkers,
  });
  const retry = useMemo(
    () => () =>
      void client.refetchQueries({
        predicate: (cached) => {
          const [scope, question] = cached.queryKey as [string, Query_Deserialize | undefined];
          return (
            scope === CORE_QUERY_KEY &&
            question?.type === "markers" &&
            !!question.nodes &&
            cached.state.status === "error"
          );
        },
      }),
    [client],
  );
  return { ...read, retry };
}
