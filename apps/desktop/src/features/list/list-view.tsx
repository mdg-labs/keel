import { ArrowDownIcon, ArrowUpIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { type Condition, itemsFilter, localToday } from "@/features/filters/ast";
import { useHiddenNotice } from "@/features/filters/hidden-notice";
import type { GroupBy } from "@/features/filters/url";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import { useItemLookups } from "@/features/items/lookups";
import { ErrorState } from "@/features/shell/states";
import { COLUMNS } from "./columns";
import { GroupSection } from "./group-section";
import {
  assigneeGroups,
  type Group,
  kindGroups,
  parentGroups,
  priorityGroups,
  statusGroups,
  useParentCandidates,
} from "./groups";
import { ListRow } from "./list-row";
import { DEFAULT_SORT, type ListSort, nextSorts, toSortSpecs } from "./list-search";
import { readScroll, storeScroll } from "./list-state";
import { QuickAddRow } from "./quick-add-row";
import { PAGE_SIZE, useItemPages } from "./use-item-pages";

const SKELETON_ROWS = 8;

function HeaderRow({
  sorts,
  onSortsChange,
}: {
  sorts?: readonly ListSort[];
  onSortsChange?: (sorts: ListSort[]) => void;
}) {
  const first = sorts?.[0] ?? DEFAULT_SORT;
  return (
    <TableHeader>
      <TableRow>
        {COLUMNS.map((column) => {
          const sortKey = column.sort;
          const active = sorts && sortKey === first.column ? first.direction : null;
          return (
            <TableHead
              aria-sort={active ?? (sortKey ? "none" : undefined)}
              key={column.id}
            >
              {sortKey && sorts && onSortsChange ? (
                <Button
                  className="-ms-2"
                  onClick={() => onSortsChange(nextSorts(sorts, sortKey))}
                  size="xs"
                  variant="ghost"
                >
                  {column.header}
                  {active === "ascending" ? <ArrowUpIcon aria-hidden /> : null}
                  {active === "descending" ? <ArrowDownIcon aria-hidden /> : null}
                </Button>
              ) : (
                column.header
              )}
            </TableHead>
          );
        })}
      </TableRow>
    </TableHeader>
  );
}

function LoadingRows() {
  return (
    <div aria-label="Loading items" role="status">
      <Table>
        <HeaderRow />
        <TableBody>
          {Array.from({ length: SKELETON_ROWS }, (_, row) => (
            <TableRow key={row}>
              {COLUMNS.map((column) => (
                <TableCell key={column.id}>
                  <Skeleton className="h-4 w-full min-w-12" />
                </TableCell>
              ))}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}

const NO_CONDITIONS: readonly Condition[] = [];

/**
 * A project's epics, tasks and subtasks as a sortable table. Pages load as the end of the loaded
 * rows is reached; the footer says how many are loaded of how many match. The sort, the filter
 * bar's conditions, the grouping and what a click on a row opens are the caller's (the route
 * keeps them in the URL).
 *
 * Grouped, the list is one section per value of the grouping key, each its own query (see
 * `GroupSection`); the one query for the whole list then only counts, to tell an empty result
 * from a refused query.
 */
export function ListView({
  projectId,
  sorts,
  onSortsChange,
  conditions = NO_CONDITIONS,
  group = null,
  onClearFilters = () => {},
  today,
  onOpenItem,
  onTotal,
  pageSize = PAGE_SIZE,
}: {
  projectId: string;
  sorts: readonly ListSort[];
  onSortsChange: (sorts: ListSort[]) => void;
  conditions?: readonly Condition[];
  group?: GroupBy | null;
  onClearFilters?: () => void;
  /** The local calendar day the relative date conditions count from; now by default. */
  today?: string;
  onOpenItem: (id: string) => void;
  /** Told how many items match the conditions once that is known, and `null` while it is not. */
  onTotal?: (total: number | null) => void;
  pageSize?: number;
}) {
  const day = today ?? localToday();
  const grouped = group !== null;
  const lookups = useItemLookups();
  const workflow = useDetailLookups(projectId);
  const candidates = useParentCandidates(projectId, group === "parent");
  const sort = toSortSpecs(sorts);
  const filter = itemsFilter(projectId, conditions, day);
  const items = useItemPages(filter, sort, grouped ? 1 : pageSize);
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = items;
  const ready =
    items.data !== undefined &&
    !lookups.isPending &&
    lookups.error === null &&
    !workflow.isPending &&
    workflow.error === null;

  const scroller = useRef<HTMLDivElement>(null);
  const sentinel = useRef<HTMLDivElement>(null);

  // The next page is asked for when the end of the loaded rows comes into view, once nothing is
  // being fetched: the loaded pages are refreshed first, and asking in the middle of that would
  // cancel the refresh. A page that failed is not asked for again until the footer's retry, or the
  // view would loop on the error.
  useEffect(() => {
    const root = scroller.current;
    const end = sentinel.current;
    if (
      grouped ||
      !ready ||
      !root ||
      !end ||
      !hasNextPage ||
      isFetching ||
      isFetchingNextPage ||
      isFetchNextPageError
    ) {
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          void fetchNextPage({ cancelRefetch: false });
        }
      },
      { root, rootMargin: "0px 0px 200px 0px" },
    );
    observer.observe(end);
    return () => observer.disconnect();
  }, [
    grouped,
    ready,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    rows.length,
    fetchNextPage,
  ]);

  // The scroll position of the last visit is restored once the rows reach it.
  const pendingScroll = useRef<number | null>(null);
  useEffect(() => {
    pendingScroll.current = readScroll(projectId);
  }, [projectId]);
  useEffect(() => {
    const root = scroller.current;
    const target = pendingScroll.current;
    if (grouped || !ready || !root || target === null) return;
    root.scrollTop = target;
    if (root.scrollTop >= target - 1 || !hasNextPage) pendingScroll.current = null;
  }, [grouped, projectId, ready, rows.length, hasNextPage]);

  // The "New item" dialog, open with the title a quick add handed over, if it did.
  const [dialog, setDialog] = useState<{ title: string } | null>(null);
  const hidden = useHiddenNotice(projectId, conditions, day, onClearFilters);

  const matches = items.data === undefined ? null : total;
  useEffect(() => {
    onTotal?.(matches);
    return () => onTotal?.(null);
  }, [onTotal, matches]);

  const saveTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(saveTimer.current), []);

  if (
    items.isPending ||
    lookups.isPending ||
    workflow.isPending ||
    (group === "parent" && candidates.isPending)
  ) {
    return <LoadingRows />;
  }
  if (items.isError && items.data === undefined) {
    return (
      <div className="p-3">
        <ErrorState
          error={items.error}
          onRetry={() => void items.refetch()}
          title="The items could not be loaded"
        />
      </div>
    );
  }
  if (lookups.error) {
    return (
      <div className="p-3">
        <ErrorState
          error={lookups.error}
          onRetry={lookups.refetch}
          title="The statuses and people could not be loaded"
        />
      </div>
    );
  }
  if (workflow.error) {
    return (
      <div className="p-3">
        <ErrorState
          error={workflow.error}
          onRetry={workflow.refetch}
          title="The project's workflow could not be loaded"
        />
      </div>
    );
  }
  if (candidates.isError) {
    return (
      <div className="p-3">
        <ErrorState
          error={candidates.error}
          onRetry={() => void candidates.refetch()}
          title="The parents to group by could not be loaded"
        />
      </div>
    );
  }
  const empty = total === 0 && rows.length === 0;
  const context = {
    statuses: lookups.statuses,
    people: lookups.people,
    workflow: workflow.workflow,
    workflowStatuses: workflow.statuses,
  };
  let groups: Group[] = [];
  if (group === "status") groups = statusGroups(workflow.statuses);
  if (group === "assignee") groups = assigneeGroups(lookups.people);
  if (group === "priority") groups = priorityGroups();
  if (group === "kind") groups = kindGroups();
  if (group === "parent") groups = parentGroups(projectId, candidates.data?.rows ?? []);
  const unlisted = candidates.data ? Math.max(0, candidates.data.total - candidates.data.rows.length) : 0;

  // One tree for the empty and the filled list: the first item added from the quick add row turns
  // the one into the other, and the row (its focus and its next title) has to survive that.
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {empty ? (
        conditions.length > 0 ? (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>No items match</EmptyTitle>
              <EmptyDescription>No epic, task or subtask matches the filters.</EmptyDescription>
            </EmptyHeader>
            <Button onClick={onClearFilters} size="sm" variant="outline">
              Clear filters
            </Button>
          </Empty>
        ) : (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>No items yet</EmptyTitle>
              <EmptyDescription>This project has no epics, tasks or subtasks.</EmptyDescription>
            </EmptyHeader>
          </Empty>
        )
      ) : (
        <>
          {group === "assignee" ? (
            <p className="px-3 text-muted-foreground text-xs">
              An item with several assignees is listed under each of them.
            </p>
          ) : null}
          {unlisted > 0 ? (
            <p className="px-3 text-muted-foreground text-xs">
              Only the first {candidates.data?.rows.length.toLocaleString()} epics and tasks are
              offered as parents; the items under the others are not listed.
            </p>
          ) : null}
          <div
            className="border-y"
            data-testid="list-scroller"
            onScroll={(event) => {
              const top = event.currentTarget.scrollTop;
              window.clearTimeout(saveTimer.current);
              saveTimer.current = window.setTimeout(() => storeScroll(projectId, top), 200);
            }}
            ref={scroller}
            // The list scrolls inside the page, and the scrolling is what loads the next page, so it
            // does not wait for a stylesheet.
            style={{ maxHeight: "calc(100svh - 14rem)", overflow: "auto" }}
          >
            <Table>
              <HeaderRow onSortsChange={onSortsChange} sorts={sorts} />
              {grouped ? (
                groups.map((entry) => (
                  <GroupSection
                    context={context}
                    filter={itemsFilter(projectId, conditions, day, [entry.filter])}
                    key={entry.id}
                    label={entry.label}
                    onOpenItem={onOpenItem}
                    pageSize={pageSize}
                    sort={sort}
                  />
                ))
              ) : (
                <TableBody>
                  {rows.map((row) => (
                    <ListRow
                      context={context}
                      key={row.node.id}
                      onOpenItem={onOpenItem}
                      row={row}
                    />
                  ))}
                </TableBody>
              )}
            </Table>
            <div aria-hidden className="h-px" ref={sentinel} />
          </div>
        </>
      )}
      <div className="flex flex-col gap-2 px-3">
        {hidden.notice}
        <QuickAddRow
          onCreated={(id, title) => void hidden.onCreated(id, title)}
          onNeedsFields={(title) => setDialog({ title })}
          projectId={projectId}
        />
      </div>
      <CreateItemDialog
        initialTitle={dialog?.title}
        onOpenChange={(open) => {
          if (!open) setDialog(null);
        }}
        open={dialog !== null}
        projectId={projectId}
      />
      {empty ? null : (
        <div className="flex items-center gap-3 px-3 pb-2 text-muted-foreground text-sm">
          {grouped ? null : (
            <p aria-live="polite">
              {rows.length.toLocaleString()} of {total.toLocaleString()}
            </p>
          )}
          {isFetchingNextPage ? <span>Loading more&hellip;</span> : null}
          {items.isError ? (
            <ErrorState
              error={items.error}
              onRetry={() => void (isFetchNextPageError ? fetchNextPage() : items.refetch())}
              title={
                isFetchNextPageError
                  ? "The next items could not be loaded"
                  : "The items could not be refreshed"
              }
            />
          ) : null}
        </div>
      )}
    </div>
  );
}
