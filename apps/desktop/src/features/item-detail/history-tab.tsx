import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { HistoryEntryView } from "@/features/history/entry";
import { useHistoryNames } from "@/features/history/use-history-names";
import { useHistoryPages } from "@/features/history/use-history-pages";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";

function LoadingHistory() {
  return (
    <div aria-label="Loading history" className="flex flex-col gap-3" role="status">
      <Skeleton className="h-4 w-1/3" />
      <Skeleton className="h-12 w-full" />
      <Skeleton className="h-12 w-full" />
    </div>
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
  if (history.entries.length === 0) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>No history yet</EmptyTitle>
          <EmptyDescription>Changes to this item are listed here.</EmptyDescription>
        </EmptyHeader>
      </Empty>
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
      <ol className="flex flex-col divide-y">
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
