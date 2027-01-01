import { ActivityIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { useHistoryNames } from "@/features/history/use-history-names";
import { useHistoryPages } from "@/features/history/use-history-pages";
import { ReadingColumn } from "@/features/shell/reading-page";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import { DayGroups } from "./day-groups";
import { type SinceChoice, SinceFilter, sinceTimestamp } from "./since-filter";

/** The skeleton of a feed: a day heading and a few entries, drawn only after the delay. */
function LoadingActivity() {
  return (
    <Delayed>
      <div aria-label="Loading activity" className="flex flex-col gap-4" role="status">
        <Skeleton className="h-4 w-24" />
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

/** The period that is chosen and the timestamp it was worked out to when it was chosen. */
type Period = { choice: SinceChoice; since: number | null };

/**
 * The activity of the workspace: every change, newest first, in a timeline for each local day,
 * from the start of the period the filter names. The timestamp is worked out when a period is
 * chosen, so the query keeps one key while the feed is open and `core-changed` refetches it like
 * any other core query. Entries load a page at a time. Names (people, workflows, fields) come from
 * the lists the item History tab reads; a list that fails leaves the entries on screen with
 * "unknown" in place of its names.
 */
export function ActivityPage({ pageSize }: { pageSize?: number }) {
  const [period, setPeriod] = useState<Period>({ choice: "all", since: null });
  const feed = useHistoryPages(
    period.since === null ? { type: "activity" } : { type: "activity", since: period.since },
    pageSize,
  );
  const { names, failed: namesFailed, retry: retryNames } = useHistoryNames();

  // A page can hold nothing that is listed while older ones do.
  const nothing = feed.entries.length === 0 && !feed.hasNextPage;

  let content;
  if (feed.isPending) {
    content = <LoadingActivity />;
  } else if (feed.isError && feed.data === undefined) {
    content = (
      <ErrorState
        error={feed.error}
        onRetry={() => void feed.refetch()}
        title="The activity could not be loaded"
      />
    );
  } else if (nothing && feed.isError) {
    // A refresh failed over an empty page that was loaded earlier: the feed is not known to be empty.
    content = (
      <ErrorState
        error={feed.error}
        onRetry={() => void feed.refetch()}
        title="The activity could not be refreshed"
      />
    );
  } else if (nothing) {
    content =
      period.choice === "all" ? (
        <EmptyState
          description="Changes to the workspace are listed here."
          icon={ActivityIcon}
          size="compact"
          title="No activity yet"
        />
      ) : (
        <EmptyState
          description="Choose a longer period to see older changes."
          icon={ActivityIcon}
          size="compact"
          title="No activity in this period"
        />
      );
  } else {
    const { isFetching, isFetchingNextPage, isFetchNextPageError, hasNextPage } = feed;
    content = (
      <div className="flex flex-col gap-4">
        <DayGroups entries={feed.entries} names={names} />
        <div className="flex flex-col items-start gap-2">
          <p className="text-muted-foreground text-xs">
            Showing {feed.entries.length.toLocaleString()} of {hasNextPage ? "up to " : ""}
            {feed.total.toLocaleString()}
          </p>
          {feed.isError ? (
            <ErrorState
              error={feed.error}
              onRetry={() =>
                void (isFetchNextPageError ? feed.fetchNextPage({ cancelRefetch: false }) : feed.refetch())
              }
              title={
                isFetchNextPageError
                  ? "Older activity could not be loaded"
                  : "The activity could not be refreshed"
              }
            />
          ) : null}
          {isFetchingNextPage ? (
            <span className="text-muted-foreground text-xs">Loading older&hellip;</span>
          ) : null}
          {hasNextPage && !isFetching && !feed.isError ? (
            <Button onClick={() => void feed.fetchNextPage({ cancelRefetch: false })} size="sm" variant="outline">
              Load older
            </Button>
          ) : null}
        </div>
      </div>
    );
  }

  return (
    <ReadingColumn data-slot="activity-page">
      <SinceFilter
        onChange={(choice) => setPeriod({ choice, since: sinceTimestamp(choice) })}
        value={period.choice}
      />
      {namesFailed ? (
        <ErrorState
          error={{ message: "Some names are shown as unknown." }}
          onRetry={retryNames}
          title="Names could not be loaded"
        />
      ) : null}
      {content}
    </ReadingColumn>
  );
}
