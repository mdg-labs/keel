import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { type Condition, itemsFilter } from "@/features/filters/ast";
import { ItemCard } from "@/features/items/card";
import { useItemPages } from "@/features/list/use-item-pages";
import { ErrorState } from "@/features/shell/states";
import type {
  LocalDate,
  NodeId,
  PersonId,
  Person_Serialize,
  SortSpec_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { QuickAdd } from "./quick-add";

const SKELETON_CARDS = 3;
const RANK_ORDER: SortSpec_Deserialize[] = [{ key: { type: "rank" }, direction: "ascending" }];

/**
 * One status of the workflow: its name and how many items are shown with it (and match the filter
 * bar's conditions), the cards in rank order, "Load more" while there are more, and a quick add.
 * The cards scroll inside the column. The column asks for the items of the project that are shown
 * with its status, the `status` predicate working on the shown status, so an item whose stored
 * status was deleted is in the column of its fallback.
 */
export function Column({
  projectId,
  status,
  people,
  conditions,
  today,
  pageSize,
  onOpenItem,
  onNeedsFields,
  onCreated,
}: {
  projectId: NodeId;
  status: Status_Serialize;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  conditions: readonly Condition[];
  today: LocalDate;
  pageSize: number;
  onOpenItem: (id: string) => void;
  onNeedsFields: (title: string, status: StatusId) => void;
  onCreated: (id: string, title: string) => void;
}) {
  const items = useItemPages(
    itemsFilter(projectId, conditions, today, [
      { type: "predicate", value: { type: "status", statuses: [status.id] } },
    ]),
    RANK_ORDER,
    pageSize,
  );
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = items;

  let body;
  if (items.isPending) {
    body = (
      <div aria-label={`Loading items in ${status.name}`} className="flex flex-col gap-2" role="status">
        {Array.from({ length: SKELETON_CARDS }, (_, card) => (
          <Skeleton className="h-16 w-full rounded-2xl" key={card} />
        ))}
      </div>
    );
  } else if (items.isError && items.data === undefined) {
    body = (
      <ErrorState
        error={items.error}
        onRetry={() => void items.refetch()}
        title={`The items in ${status.name} could not be loaded`}
      />
    );
  } else {
    body = (
      <>
        {rows.length === 0 ? (
          <p className="px-1 py-2 text-muted-foreground text-sm">No items</p>
        ) : (
          rows.map((row) => (
            <ItemCard key={row.node.id} onOpen={onOpenItem} people={people} row={row} />
          ))
        )}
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
        {hasNextPage && !isFetchNextPageError ? (
          // Not offered while the column refreshes: a next page asked for then would be added to
          // the pages from before the change, and `cancelRefetch: false` keeps a refresh that
          // starts after the click from being cancelled.
          <Button
            disabled={isFetching}
            onClick={() => void fetchNextPage({ cancelRefetch: false })}
            size="sm"
            variant="outline"
          >
            {isFetchingNextPage ? "Loading more…" : "Load more"}
          </Button>
        ) : null}
      </>
    );
  }

  return (
    <section
      aria-label={status.name}
      className="flex w-72 shrink-0 flex-col gap-2 rounded-2xl bg-muted/40 p-2"
    >
      <header className="flex items-center gap-2 px-1">
        <span
          aria-hidden
          className="size-2 shrink-0 rounded-full"
          data-slot="status-color"
          style={{ backgroundColor: status.color }}
        />
        <h2 className="truncate font-medium text-sm">{status.name}</h2>
        {items.isPending ? null : (
          <span aria-label={`${total} items`} className="text-muted-foreground text-xs">
            {total.toLocaleString()}
          </span>
        )}
      </header>
      <div
        className="flex flex-col gap-2"
        data-testid="column-cards"
        // The cards scroll inside the column, so the column does not wait for a stylesheet.
        style={{ maxHeight: "calc(100svh - 17rem)", overflowY: "auto" }}
      >
        {body}
      </div>
      <QuickAdd
        onCreated={onCreated}
        onNeedsFields={onNeedsFields}
        projectId={projectId}
        status={status.id}
        statusName={status.name}
      />
    </section>
  );
}
