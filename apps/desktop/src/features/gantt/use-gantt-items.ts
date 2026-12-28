import { useEffect, useMemo } from "react";
import { type Condition, itemsFilter } from "@/features/filters/ast";
import { datedFilter } from "@/features/calendar/use-calendar-items";
import { useItemPages } from "@/features/list/use-item-pages";
import type { LocalDate, NodeId, SortSpec_Deserialize } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";
import { buildItems, type GanttItem } from "./data";

/** The most rows one page of the core holds (`MAX_PAGE_LIMIT`). */
const PAGE_LIMIT = 1000;

/** The order of the outline: depth-first through the tree, siblings in their order, which a move changes and the rank does not. */
const TREE_ORDER: SortSpec_Deserialize[] = [{ key: { type: "tree" }, direction: "ascending" }];

/** The order of the reads that only count: any would do, and ranks cost the core the least. */
const RANK_ORDER: SortSpec_Deserialize[] = [{ key: { type: "rank" }, direction: "ascending" }];

/** What the chart is drawn from, and which of the states of docs/design.md section 6.9 it is in. */
export type GanttItems =
  | { state: "pending" }
  | { state: "error"; error: CoreError; retry: () => void }
  | {
      state: "ready";
      /** The items that match the conditions, as the outline: every page of them is loaded. */
      items: readonly GanttItem[];
      /**
       * Whether the project has no item with a date, or the conditions hide every one that has;
       * `null` when a count that says so could not be refreshed.
       */
      empty: "none" | "filtered" | null;
      /** A refresh or a further page failed while the rows read before are still shown. */
      stale: { error: CoreError; retry: () => void } | null;
      /** Pages are still to be read: the items are those so far. */
      loading: boolean;
    };

/**
 * Reads what the Gantt chart shows: the items of the project that match `conditions`, a page of at
 * most 1,000 at a time until the total is read, in the order of the tree; whether the project has
 * dated items at all and whether the conditions leave any, which tell an empty project from a
 * filter that hides everything; and the project's statuses, which colour the bars. A request that
 * fails is an `error`, never an empty chart; a refetch that fails after rows were read keeps them
 * and is a `stale` hint.
 */
export function useGanttItems(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
): GanttItems {
  const filtered = conditions.length > 0;
  const all = useItemPages(itemsFilter(projectId, conditions, today), TREE_ORDER, PAGE_LIMIT);
  const dated = useItemPages(itemsFilter(projectId, [], today, [datedFilter()]), RANK_ORDER, 1);
  const datedMatching = useItemPages(
    itemsFilter(projectId, conditions, today, [datedFilter()]),
    RANK_ORDER,
    1,
    filtered,
  );
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");

  const { hasNextPage, isFetching, isFetchNextPageError, fetchNextPage } = all;
  useEffect(() => {
    if (hasNextPage && !isFetching && !isFetchNextPageError) {
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [hasNextPage, isFetching, isFetchNextPageError, fetchNextPage]);

  const statuses = useMemo(() => {
    const workflow = workflows.data?.find((candidate) => candidate.id === project.data?.workflow);
    return new Map((workflow?.statuses ?? []).map((status) => [status.id, status]));
  }, [workflows.data, project.data]);
  const items = useMemo(() => buildItems(all.rows, statuses, today), [all.rows, statuses, today]);

  const reads = [all, dated, ...(filtered ? [datedMatching] : []), project, workflows] as const;
  const allRead = reads.every((read) => read.data !== undefined);
  const failed = reads.find((read) => read.isError && read.data === undefined);
  if (failed) {
    const error = failed.error as CoreError;
    return {
      state: "error",
      error,
      retry: () => {
        for (const read of reads) if (read.isError) void read.refetch();
      },
    };
  }
  if (!allRead) return { state: "pending" };

  const stale = reads.find((read) => read.isError);
  // A count whose refresh failed is the one read before, so it says nothing about what is there now.
  let empty: "none" | "filtered" | null = null;
  if (!dated.isError && dated.total === 0) empty = "none";
  else if (filtered && !datedMatching.isError && !dated.isError && datedMatching.total === 0) {
    empty = "filtered";
  }
  return {
    state: "ready",
    items,
    empty,
    stale: stale
      ? {
          error: stale.error as CoreError,
          retry: () => {
            if (stale === all && isFetchNextPageError) void fetchNextPage({ cancelRefetch: false });
            else void stale.refetch();
          },
        }
      : null,
    loading: hasNextPage && !isFetchNextPageError,
  };
}
