import { useEffect, useMemo } from "react";
import { type Condition, fitsLimits, itemsFilter } from "@/features/filters/ast";
import { useItemPages } from "@/features/list/use-item-pages";
import type {
  Filter_Deserialize,
  ItemRow_Serialize,
  LocalDate,
  NodeId,
  Predicate_Deserialize,
  SortSpec_Deserialize,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

/** The most rows one page of the core holds (`MAX_PAGE_LIMIT`). */
const PAGE_LIMIT = 1000;

const RANK_ORDER: SortSpec_Deserialize[] = [{ key: { type: "rank" }, direction: "ascending" }];

const predicate = (value: Predicate_Deserialize): Filter_Deserialize => ({ type: "predicate", value });

/**
 * The items that are on at least one day of `from` to `to`: a date in it, or the days from one
 * date to the other around it. The core accepts a start after the due date, and such an item is on
 * the days between the two, so the spanning case is there for both orders.
 */
export function overlapFilter(from: LocalDate, to: LocalDate): Filter_Deserialize {
  return {
    type: "or",
    value: [
      predicate({ type: "start_date", date: { type: "between", from, to } }),
      predicate({ type: "due_date", date: { type: "between", from, to } }),
      {
        type: "and",
        value: [
          predicate({ type: "start_date", date: { type: "before", date: from } }),
          predicate({ type: "due_date", date: { type: "after", date: to } }),
        ],
      },
      {
        type: "and",
        value: [
          predicate({ type: "due_date", date: { type: "before", date: from } }),
          predicate({ type: "start_date", date: { type: "after", date: to } }),
        ],
      },
    ],
  };
}

/**
 * What the calendar adds to the filter bar's conditions, as the room they must leave in the core's
 * limits (the size of `overlapFilter` does not depend on the days): the filter bar of the calendar
 * offers conditions up to it.
 */
export const CALENDAR_RESERVE: readonly Filter_Deserialize[] = [overlapFilter("2000-01-01", "2000-01-01")];

/** The items that have a start date or a due date. */
export function datedFilter(): Filter_Deserialize {
  return {
    type: "or",
    value: [
      { type: "not", value: predicate({ type: "start_date", date: { type: "empty" } }) },
      { type: "not", value: predicate({ type: "due_date", date: { type: "empty" } }) },
    ],
  };
}

/** What the calendar is drawn from, and which of the states of docs/design.md section 6.9 it is in. */
export type CalendarItems =
  | { state: "pending" }
  | { state: "error"; error: CoreError; retry?: () => void }
  | {
      state: "ready";
      /** The items on at least one day of the range, in rank order; every page of them is loaded. */
      rows: readonly ItemRow_Serialize[];
      statuses: ReadonlyMap<string, Status_Serialize>;
      /**
       * Whether the project has no item with a date, or the conditions hide every one that has;
       * `null` when a count that says so could not be refreshed.
       */
      empty: "none" | "filtered" | null;
      /** A refresh or a further page failed while the rows read before are still shown. */
      stale: { error: CoreError; retry: () => void } | null;
      /** Pages of the range are still to be read: the rows are those so far. */
      loading: boolean;
    };

/**
 * Reads what the calendar shows: the items of the project that match `conditions` and are on at
 * least one day of `from` to `to`, a page of at most 1,000 at a time until the total is read;
 * whether the project has dated items at all, and whether the conditions leave any, which tell an
 * empty project from a filter that hides everything; and the project's statuses, which the
 * chips' marks are drawn from. A request that fails is an `error`, never an empty calendar, and so
 * are conditions that leave no room for the range's overlap in the core's limits: nothing is asked
 * for them, and none is dropped; removing conditions from the filter bar clears it.
 */
export function useCalendarItems(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
  from: LocalDate,
  to: LocalDate,
): CalendarItems {
  const filtered = conditions.length > 0;
  const fits = useMemo(() => fitsLimits(conditions, CALENDAR_RESERVE), [conditions]);
  const range = useItemPages(
    itemsFilter(projectId, conditions, today, [overlapFilter(from, to)]),
    RANK_ORDER,
    PAGE_LIMIT,
    fits,
  );
  const dated = useItemPages(itemsFilter(projectId, [], today, [datedFilter()]), RANK_ORDER, 1);
  const datedMatching = useItemPages(
    itemsFilter(projectId, conditions, today, [datedFilter()]),
    RANK_ORDER,
    1,
    filtered && fits,
  );
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");

  const { hasNextPage, isFetching, isFetchNextPageError, fetchNextPage } = range;
  useEffect(() => {
    if (hasNextPage && !isFetching && !isFetchNextPageError) {
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [hasNextPage, isFetching, isFetchNextPageError, fetchNextPage]);

  const statuses = useMemo(() => {
    const workflow = workflows.data?.find((candidate) => candidate.id === project.data?.workflow);
    return new Map((workflow?.statuses ?? []).map((status) => [status.id, status]));
  }, [workflows.data, project.data]);

  if (!fits) {
    return {
      state: "error",
      error: CoreError.framework(
        "There are too many conditions for the calendar to ask for the days it shows. Remove some to see it.",
      ),
    };
  }
  const reads = [
    range,
    dated,
    ...(filtered ? [datedMatching] : []),
    project,
    workflows,
  ] as const;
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
  if (reads.some((read) => read.data === undefined)) return { state: "pending" };

  const stale = reads.find((read) => read.isError);
  // A count whose refresh failed is the one read before, so it says nothing about what is there now.
  let empty: "none" | "filtered" | null = null;
  if (!dated.isError && dated.total === 0) empty = "none";
  else if (filtered && !datedMatching.isError && !dated.isError && datedMatching.total === 0) {
    empty = "filtered";
  }
  return {
    state: "ready",
    rows: range.rows,
    statuses,
    empty,
    stale: stale
      ? {
          error: stale.error as CoreError,
          retry: () => {
            if (stale === range && isFetchNextPageError) void fetchNextPage({ cancelRefetch: false });
            else void stale.refetch();
          },
        }
      : null,
    loading: hasNextPage && !isFetchNextPageError,
  };
}
