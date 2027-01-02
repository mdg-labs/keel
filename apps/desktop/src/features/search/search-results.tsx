import { useEffect, useRef } from "react";
import { ItemKey, KindIcon, StatusMark } from "@/components/marks";
import { ItemRow, SkeletonRow, ZONE } from "@/components/item-row/item-row";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type {
  ItemRow_Serialize,
  NodeId,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import { MarkedText } from "./marked-text";
import type { useSearchPages } from "./use-search";

const SKELETON_ROWS = 8;

/**
 * The zones of a result row: status mark, key, kind, title (the rest) and, when the search spans
 * projects, the project's name. The title shrinks first.
 */
const WITH_PROJECT = "grid-cols-[14px_80px_14px_minmax(0,1fr)_minmax(0,10rem)]";
const WITHOUT_PROJECT = "grid-cols-[14px_80px_14px_minmax(0,1fr)]";

/** What stands in for the results while the core searches: skeleton rows, after 200 ms. */
export function LoadingResults() {
  return (
    <div className="min-h-0 flex-1 overflow-hidden">
      <Delayed>
        <div aria-label="Searching" role="status">
          {Array.from({ length: SKELETON_ROWS }, (_, row) => (
            <SkeletonRow key={row} template={WITH_PROJECT}>
              <Skeleton className="size-3.5 rounded-full" />
              <Skeleton className="h-3 w-14" />
              <Skeleton className="size-3.5" />
              <Skeleton className="h-3.5 w-3/5" />
              <Skeleton className="h-3 w-20" />
            </SkeletonRow>
          ))}
        </div>
      </Delayed>
    </div>
  );
}

/**
 * The matches of a search in the order the core ranks them, as rows (docs/design.md section 6.3)
 * that fill the pane and scroll inside it, each with its status mark, key, kind, its title with
 * the matched words marked, an excerpt of the description under it when the description matched
 * and, when the search spans projects, its project. The next page is asked for when the end of
 * the loaded rows comes into view, as in the list.
 */
export function SearchResults({
  search,
  projectNames,
  statuses,
  showProject,
  openItem,
  onOpenItem,
}: {
  search: ReturnType<typeof useSearchPages>;
  projectNames: ReadonlyMap<NodeId, string>;
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  /** Whether the rows name their project: when the search is not limited to one. */
  showProject: boolean;
  /** The item whose detail panel is open: its row is shown as selected. */
  openItem?: NodeId;
  onOpenItem: (id: NodeId) => void;
}) {
  const { rows, hasNextPage, isFetching, isFetchingNextPage, isFetchNextPageError, fetchNextPage } =
    search;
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
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        className="min-h-0 flex-1"
        data-testid="search-scroller"
        ref={scroller}
        // The results fill the pane and scroll inside it, and the scrolling is what loads the next
        // page, so it does not wait for a stylesheet.
        style={{ overflow: "auto" }}
      >
        <div aria-label="Search results" role="table">
          {rows.map((row) => (
            <ResultRow
              key={row.node.id}
              onOpenItem={onOpenItem}
              project={showProject ? (projectNames.get(row.project) ?? null) : undefined}
              row={row}
              selected={row.node.id === openItem}
              status={row.shown_status === null ? undefined : statuses.get(row.shown_status)}
            />
          ))}
        </div>
        <div aria-hidden className="h-px" ref={sentinel} />
      </div>
      <div className="flex flex-col px-3 text-muted-foreground text-xs empty:hidden">
        {isFetchingNextPage ? <span className="py-1.5">Loading more&hellip;</span> : null}
        {search.isError ? (
          <ErrorState
            error={search.error}
            onRetry={() => void (isFetchNextPageError ? fetchNextPage({ cancelRefetch: false }) : search.refetch())}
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

/**
 * One match. A click on the row opens the item; the title is the button a keyboard reaches. A
 * match in the description adds a second line, the excerpt, in Small and muted; a row that matched
 * in the title alone stays one line. The marks are the core's ranges. `project` is `undefined` when
 * the rows do not name their project, `null` when the project is not known.
 */
function ResultRow({
  row,
  project,
  status,
  selected,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  project: string | null | undefined;
  status: Status_Serialize | undefined;
  selected: boolean;
  onOpenItem: (id: NodeId) => void;
}) {
  const { node } = row;
  const excerpt = row.search?.excerpt ?? null;
  return (
    <ItemRow
      className={cn("cursor-pointer", excerpt && "h-auto min-h-8 py-1")}
      data-item-id={node.id}
      onClick={() => onOpenItem(node.id)}
      selected={selected}
      template={project === undefined ? WITHOUT_PROJECT : WITH_PROJECT}
    >
      <div className={ZONE} role="cell">
        {status ? (
          <StatusMark category={status.category} color={status.color} label={status.name} />
        ) : null}
      </div>
      <div className={ZONE} role="cell">
        <ItemKey>{node.key}</ItemKey>
      </div>
      <div className={ZONE} role="cell">
        {node.kind === "project" ? null : <KindIcon kind={node.kind} />}
      </div>
      <div className={cn(ZONE, "flex-col items-start")} role="cell">
        <button
          className="block min-w-0 max-w-full cursor-pointer truncate rounded-sm text-left font-medium text-ui outline-none"
          data-row-focus
          type="button"
        >
          <MarkedText ranges={row.search?.title ?? []} selected={selected} text={node.title} />
        </button>
        {excerpt ? (
          <span
            className="block min-w-0 max-w-full truncate text-muted-foreground text-xs"
            data-slot="search-excerpt"
          >
            {excerpt.cut_before ? "\u2026" : null}
            <MarkedText ranges={excerpt.ranges} selected={selected} text={excerpt.text} />
            {excerpt.cut_after ? "\u2026" : null}
          </span>
        ) : null}
      </div>
      {project === undefined ? null : (
        <div className={ZONE} role="cell">
          <span className="truncate text-muted-foreground text-xs">{project ?? "Unknown project"}</span>
        </div>
      )}
    </ItemRow>
  );
}
