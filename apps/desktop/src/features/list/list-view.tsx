import { ArrowDownIcon, ArrowUpIcon, PlusIcon } from "lucide-react";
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
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import { useItemLookups } from "@/features/items/lookups";
import { ErrorState } from "@/features/shell/states";
import { COLUMNS } from "./columns";
import { ListRow } from "./list-row";
import { type ListSort, nextSort, toSortSpec } from "./list-search";
import { readScroll, storeScroll } from "./list-state";
import { QuickAddRow } from "./quick-add-row";
import { PAGE_SIZE, useItemPages } from "./use-item-pages";

const SKELETON_ROWS = 8;

function HeaderRow({
  sort,
  onSortChange,
}: {
  sort?: ListSort;
  onSortChange?: (sort: ListSort) => void;
}) {
  return (
    <TableHeader>
      <TableRow>
        {COLUMNS.map((column) => {
          const sortKey = column.sort;
          const active = sort && sortKey === sort.column ? sort.direction : null;
          return (
            <TableHead
              aria-sort={active ?? (sortKey ? "none" : undefined)}
              key={column.id}
            >
              {sortKey && sort && onSortChange ? (
                <Button
                  className="-ms-2"
                  onClick={() => onSortChange(nextSort(sort, sortKey))}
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

/**
 * A project's epics, tasks and subtasks as a sortable table. Pages load as the end of the loaded
 * rows is reached; the footer says how many are loaded of how many match. The sort and what a
 * click on a row opens are the caller's (the route keeps them in the URL).
 */
export function ListView({
  projectId,
  sort,
  onSortChange,
  onOpenItem,
  pageSize = PAGE_SIZE,
}: {
  projectId: string;
  sort: ListSort;
  onSortChange: (sort: ListSort) => void;
  onOpenItem: (id: string) => void;
  pageSize?: number;
}) {
  const lookups = useItemLookups();
  const workflow = useDetailLookups(projectId);
  const items = useItemPages(projectId, toSortSpec(sort), pageSize);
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
    if (!ready || !root || target === null) return;
    root.scrollTop = target;
    if (root.scrollTop >= target - 1 || !hasNextPage) pendingScroll.current = null;
  }, [projectId, ready, rows.length, hasNextPage]);

  // The "New item" dialog, open with the title a quick add handed over, if it did.
  const [dialog, setDialog] = useState<{ title: string } | null>(null);

  const saveTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(saveTimer.current), []);

  if (items.isPending || lookups.isPending || workflow.isPending) return <LoadingRows />;
  if (items.isError && items.data === undefined) {
    return (
      <ErrorState
        error={items.error}
        onRetry={() => void items.refetch()}
        title="The items could not be loaded"
      />
    );
  }
  if (lookups.error) {
    return (
      <ErrorState
        error={lookups.error}
        onRetry={lookups.refetch}
        title="The statuses and people could not be loaded"
      />
    );
  }
  if (workflow.error) {
    return (
      <ErrorState
        error={workflow.error}
        onRetry={workflow.refetch}
        title="The project's workflow could not be loaded"
      />
    );
  }
  const empty = total === 0 && rows.length === 0;
  const context = {
    statuses: lookups.statuses,
    people: lookups.people,
    workflow: workflow.workflow,
    workflowStatuses: workflow.statuses,
  };
  // One tree for the empty and the filled list: the first item added from the quick add row turns
  // the one into the other, and the row (its focus and its next title) has to survive that.
  return (
    <div className="flex min-h-0 flex-col gap-2">
      <div className="flex justify-end">
        <Button onClick={() => setDialog({ title: "" })} size="sm">
          <PlusIcon />
          New item
        </Button>
      </div>
      {empty ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No items yet</EmptyTitle>
            <EmptyDescription>This project has no epics, tasks or subtasks.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <div
          className="rounded-lg border"
          data-testid="list-scroller"
          onScroll={(event) => {
            const top = event.currentTarget.scrollTop;
            window.clearTimeout(saveTimer.current);
            saveTimer.current = window.setTimeout(() => storeScroll(projectId, top), 200);
          }}
          ref={scroller}
          // The list scrolls inside the page, and the scrolling is what loads the next page, so it
          // does not wait for a stylesheet.
          style={{ maxHeight: "calc(100svh - 12rem)", overflow: "auto" }}
        >
          <Table>
            <HeaderRow onSortChange={onSortChange} sort={sort} />
            <TableBody>
              {rows.map((row) => (
                <ListRow context={context} key={row.node.id} onOpenItem={onOpenItem} row={row} />
              ))}
            </TableBody>
          </Table>
          <div aria-hidden className="h-px" ref={sentinel} />
        </div>
      )}
      <QuickAddRow onNeedsFields={(title) => setDialog({ title })} projectId={projectId} />
      <CreateItemDialog
        initialTitle={dialog?.title}
        onOpenChange={(open) => {
          if (!open) setDialog(null);
        }}
        open={dialog !== null}
        projectId={projectId}
      />
      {empty ? null : (
        <div className="flex items-center gap-3 text-muted-foreground text-sm">
          <p aria-live="polite">
            {rows.length.toLocaleString()} of {total.toLocaleString()}
          </p>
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
