import { useEffect, useRef } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { StatusBadge } from "@/features/items/status-badge";
import { ErrorState } from "@/features/shell/states";
import type {
  ItemRow_Serialize,
  NodeId,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import type { useSearchPages } from "./use-search";

const SKELETON_ROWS = 6;
const COLUMNS = ["Key", "Title", "Project", "Status"] as const;

export function LoadingResults() {
  return (
    <div aria-label="Searching" role="status">
      <Table>
        <TableHeader>
          <TableRow>
            {COLUMNS.map((column) => (
              <TableHead key={column}>{column}</TableHead>
            ))}
          </TableRow>
        </TableHeader>
        <TableBody>
          {Array.from({ length: SKELETON_ROWS }, (_, row) => (
            <TableRow key={row}>
              {COLUMNS.map((column) => (
                <TableCell key={column}>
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
 * The matches of a search in the order the core ranks them, each with its key, title, project and
 * the status it is shown with. The next page is asked for when the end of the loaded rows comes
 * into view, as in the list; the footer says how many are loaded of how many match.
 */
export function SearchResults({
  search,
  projectNames,
  statuses,
  onOpenItem,
}: {
  search: ReturnType<typeof useSearchPages>;
  projectNames: ReadonlyMap<NodeId, string>;
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  onOpenItem: (id: NodeId) => void;
}) {
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = search;
  const scroller = useRef<HTMLDivElement>(null);
  const sentinel = useRef<HTMLDivElement>(null);

  // The next page is asked for once nothing is being fetched: the loaded pages are refreshed
  // first, and asking in the middle of that would cancel the refresh. A page that failed is not
  // asked for again until the footer's retry, or the view would loop on the error.
  useEffect(() => {
    const root = scroller.current;
    const end = sentinel.current;
    if (!root || !end || !hasNextPage || isFetching || isFetchingNextPage || isFetchNextPageError) {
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
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    rows.length,
    fetchNextPage,
  ]);

  return (
    <div className="flex min-h-0 flex-col gap-2">
      <div
        className="rounded-lg border"
        data-testid="search-scroller"
        ref={scroller}
        // The results scroll inside the page, and the scrolling is what loads the next page, so
        // it does not wait for a stylesheet.
        style={{ maxHeight: "calc(100svh - 16rem)", overflow: "auto" }}
      >
        <Table>
          <TableHeader>
            <TableRow>
              {COLUMNS.map((column) => (
                <TableHead key={column}>{column}</TableHead>
              ))}
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((row) => (
              <ResultRow
                key={row.node.id}
                onOpenItem={onOpenItem}
                project={projectNames.get(row.project)}
                row={row}
                status={row.shown_status === null ? undefined : statuses.get(row.shown_status)}
              />
            ))}
          </TableBody>
        </Table>
        <div aria-hidden className="h-px" ref={sentinel} />
      </div>
      <div className="flex items-center gap-3 text-muted-foreground text-sm">
        <p aria-live="polite">
          {rows.length.toLocaleString()} of {total.toLocaleString()}
        </p>
        {isFetchingNextPage ? <span>Loading more&hellip;</span> : null}
        {search.isError ? (
          <ErrorState
            error={search.error}
            onRetry={() => void (isFetchNextPageError ? fetchNextPage() : search.refetch())}
            title={
              isFetchNextPageError
                ? "The next results could not be loaded"
                : "The results could not be refreshed"
            }
          />
        ) : null}
      </div>
    </div>
  );
}

/** One match. A click on the row opens the item; the title is the button a keyboard reaches. */
function ResultRow({
  row,
  project,
  status,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  project: string | undefined;
  status: Status_Serialize | undefined;
  onOpenItem: (id: NodeId) => void;
}) {
  return (
    <TableRow className="cursor-pointer" onClick={() => onOpenItem(row.node.id)}>
      <TableCell>
        <span className="font-mono text-muted-foreground text-xs">{row.node.key}</span>
      </TableCell>
      <TableCell>
        <button
          className="max-w-md truncate rounded-sm text-left font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring"
          type="button"
        >
          {row.node.title}
        </button>
      </TableCell>
      <TableCell>{project ?? <span className="text-muted-foreground">Unknown project</span>}</TableCell>
      <TableCell>
        <StatusBadge status={status} />
      </TableCell>
    </TableRow>
  );
}
