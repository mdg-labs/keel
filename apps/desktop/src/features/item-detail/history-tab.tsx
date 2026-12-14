import { HistoryIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { HistoryEntryView } from "@/features/history/entry";
import { useHistoryNames } from "@/features/history/use-history-names";
import { useHistoryPages } from "@/features/history/use-history-pages";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";

/** Entries as the timeline draws them: an icon, a line for who and when, a line for what. */
function LoadingHistory() {
  return (
    <Delayed>
      <div aria-label="Loading history" className="flex flex-col gap-4" role="status">
        {[0, 1, 2].map((entry) => (
          <div className="flex gap-2.5" key={entry}>
            <Skeleton className="mt-1 size-3.5 shrink-0 rounded-full" />
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
              <Skeleton className="h-4 w-1/3" />
              <Skeleton className="h-4 w-2/3" />
            </div>
          </div>
        ))}
      </div>
    </Delayed>
  );
}

/**
 * The history of an item, newest first, a page at a time. Statuses, options and people are shown
 * by name, deleted ones included; a name list that fails leaves the entries on screen with
 * "unknown" in place of its names.
 */
export function HistoryTab({ itemId }: { itemId: NodeId }) {
  const history = useHistoryPages({ type: "history", entity: { type: "node", id: itemId } });
  const { names, failed: namesFailed, retry: retryNames } = useHistoryNames();

  if (history.isPending) return <LoadingHistory />;
  if (history.isError && history.data === undefined) {
    return (
      <ErrorState
        error={history.error}
        onRetry={() => void history.refetch()}
        title="The history could not be loaded"
      />
    );
  }
  if (history.entries.length === 0 && history.isError) {
    // A refresh failed over an empty page that was loaded earlier: the page is not known to be empty.
    return (
      <ErrorState
        error={history.error}
        onRetry={() => void history.refetch()}
        title="The history could not be refreshed"
      />
    );
  }
  if (history.entries.length === 0) {
    return (
      <EmptyState
        description="Changes to this item are listed here."
        icon={HistoryIcon}
        size="compact"
        title="No history yet"
      />
    );
  }

  const { isFetching, isFetchingNextPage, isFetchNextPageError, hasNextPage } = history;
  return (
    <div className="flex flex-col gap-3">
      {namesFailed ? (
        <ErrorState
          error={{ message: "Some names are shown as unknown." }}
          onRetry={retryNames}
          title="Names could not be loaded"
        />
      ) : null}
      <ol className="flex flex-col">
        {history.entries.map((entry) => (
          <HistoryEntryView
            entry={entry}
            key={`${entry.change.peer}:${entry.change.counter}`}
            names={names}
          />
        ))}
      </ol>
      <div className="flex flex-col items-start gap-2">
        <p className="text-muted-foreground text-xs">
          Showing {history.entries.length.toLocaleString()} of {history.total.toLocaleString()}
        </p>
        {history.isError ? (
          <ErrorState
            error={history.error}
            onRetry={() =>
              void (isFetchNextPageError ? history.fetchNextPage({ cancelRefetch: false }) : history.refetch())
            }
            title={
              isFetchNextPageError
                ? "Older history could not be loaded"
                : "The history could not be refreshed"
            }
          />
        ) : null}
        {isFetchingNextPage ? <span className="text-muted-foreground text-xs">Loading older&hellip;</span> : null}
        {hasNextPage && !isFetching && !history.isError ? (
          <Button onClick={() => void history.fetchNextPage({ cancelRefetch: false })} size="sm" variant="outline">
            Load older
          </Button>
        ) : null}
      </div>
    </div>
  );
}

/** The `history` slot of the detail panel. */
export function historySlot(): (detail: ItemDetail_Serialize) => ReactNode {
  return (detail) => <HistoryTab itemId={detail.node.id} />;
}
