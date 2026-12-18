import { type UseQueryResult, useQueries } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { type Condition, itemsFilter } from "@/features/filters/ast";
import { datedFilter } from "@/features/calendar/use-calendar-items";
import { useItemPages } from "@/features/list/use-item-pages";
import type {
  ItemPage_Serialize,
  ItemRow_Serialize,
  LocalDate,
  NodeId,
  SortSpec_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreQuery } from "@/lib/use-core";
import { buildItems, type GanttItem, type SiblingOrder } from "./data";

/** The most rows one page of the core holds (`MAX_PAGE_LIMIT`). */
const PAGE_LIMIT = 1000;

/**
 * The order the items are listed in, which is the order of their ranks: the order of the flat
 * views, and the sibling order of items that were only ever created. The outline follows the
 * tree's sibling order (`useSiblingOrder`), which a move changes and the rank does not.
 */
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

/** The parents that have more than one of `rows` under them: the ones whose children can be in another order than their ranks. */
function parentsToOrder(rows: readonly ItemRow_Serialize[]): string[] {
  const counts = new Map<string, number>();
  for (const row of rows) {
    if (row.shown_parent) counts.set(row.shown_parent, (counts.get(row.shown_parent) ?? 0) + 1);
  }
  return [...counts].filter(([, count]) => count > 1).map(([parent]) => parent).sort();
}

/** The read of the children of `parent`, which gives their order in the tree: the one the outline reads and that an edit reads before it lets go of what it showed. */
export function childrenRead(parent: string) {
  const question = { type: "list_children", parent } as const;
  return { queryKey: coreQueryKey(question), queryFn: () => ask(question, "items") };
}

/** What the reads of the children of the parents give: their order, and the reads themselves. */
function combineOrders(results: UseQueryResult<ItemPage_Serialize>[]) {
  const order = new Map<string, Map<string, number>>();
  for (const { data } of results) {
    const parent = data?.rows[0]?.shown_parent;
    if (!parent) continue;
    order.set(parent, new Map(data.rows.map((row, at) => [row.node.id, at])));
  }
  return { order: order as SiblingOrder, reads: results };
}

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
  const all = useItemPages(itemsFilter(projectId, conditions, today), RANK_ORDER, PAGE_LIMIT);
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
  // The outline is in the tree's sibling order, which each parent's children list gives. Until
  // a list is read, or when it cannot be, its children stand in the order of their ranks.
  const siblings = useQueries({
    queries: useMemo(
      () =>
        parentsToOrder(all.rows).map(childrenRead),
      [all.rows],
    ),
    combine: combineOrders,
  });
  const items = useMemo(
    () => buildItems(all.rows, statuses, today, siblings.order),
    [all.rows, statuses, today, siblings.order],
  );

  const reads = [all, dated, ...(filtered ? [datedMatching] : []), project, workflows] as const;
  // The first drawing waits for the reads of the children too, so that the chart is drawn once, in
  // the order the core gave, and not again for each read that arrives after it. Once drawn it
  // stays: the reads of parents that a later page brings in do not take the chart away again.
  const [ordered, setOrdered] = useState(false);
  const orderRead = siblings.reads.every((read) => !read.isPending);
  const allRead = reads.every((read) => read.data !== undefined);
  if (allRead && orderRead && !ordered) setOrdered(true);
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
  if (!allRead || !(ordered || orderRead)) return { state: "pending" };

  const stale = [...reads, ...siblings.reads].find((read) => read.isError);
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
