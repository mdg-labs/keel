import { useDroppable } from "@dnd-kit/core";
import { SortableContext, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { PlusIcon } from "lucide-react";
import { useId, useMemo, useRef, useState } from "react";
import { Count, StatusMark } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { Condition } from "@/features/filters/ast";
import { useItemPages } from "@/features/list/use-item-pages";
import { ItemMarkersHint, ItemMarkersProvider } from "@/features/markers/marker-badge";
import { useItemMarkers } from "@/features/markers/use-item-markers";
import { Delayed, ErrorState } from "@/features/shell/states";
import type {
  LocalDate,
  NodeId,
  PersonId,
  Person_Serialize,
  Query_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import {
  type ColumnData,
  columnDropId,
  NO_SHIFT,
  SortableCard,
  useBoardDnd,
} from "./dnd/board-dnd";
import { applyMove, countChange, type Following } from "./dnd/drop";
import { type BoardKeys, useCardKeys } from "./keyboard";
import { QuickAdd } from "./quick-add";
import { columnFilter, RANK_ORDER } from "./use-board-columns";

const SKELETON_CARDS = 3;

/** A card's shape while its lane loads: the same border, padding and lines as `ItemCard`. */
export function SkeletonCard() {
  return (
    <div
      aria-hidden
      className="flex flex-col gap-1.5 rounded-card border border-card-border bg-card p-3"
    >
      <div className="flex h-5 items-center justify-between">
        <Skeleton className="h-3 w-14" />
        <Skeleton className="size-5 rounded-full" />
      </div>
      <Skeleton className="h-5 w-4/5" />
      <Skeleton className="h-5.5 w-24" />
    </div>
  );
}

/**
 * One status of the workflow as a lane (docs/design.md section 6.4): its status mark and name, how
 * many items are shown with it (and match the filter bar's conditions), an add button that
 * opens the quick add at the lane's end, the cards in rank order and "Load more" while there are
 * more. The lane fills the height of the board and its cards scroll inside it; an empty lane is
 * just the lane, and still takes a drop. The column asks for the items of the project that are shown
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
  keys,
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
  /** What the keys of a card need of the board around the column. */
  keys: BoardKeys;
}) {
  const filter = columnFilter(projectId, conditions, today, status.id);
  const items = useItemPages(filter, RANK_ORDER, pageSize);
  const pageIds = useMemo(
    () => (items.data?.pages ?? []).map((loaded) => loaded.rows.map((row) => row.node.id)),
    [items.data],
  );
  const markers = useItemMarkers(pageIds);
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = items;

  // The first card that is not loaded, read when a card is dropped at the end of the loaded ones:
  // the card is put before it, since naming only the last loaded one could leave the dropped card
  // behind the cards that are not loaded.
  const loaded = items.data?.pages.reduce((count, loadedPage) => count + loadedPage.rows.length, 0) ?? 0;
  const following: Following = hasNextPage
    ? async () => {
        const question: Query_Deserialize = {
          type: "items",
          filter,
          sort: RANK_ORDER,
          page: { limit: 1, offset: loaded },
        };
        return (await ask(question, "items")).rows[0]?.node.id ?? null;
      }
    : null;

  const dnd = useBoardDnd();
  const shownRows = useMemo(() => applyMove(rows, status.id, dnd.move), [rows, status.id, dnd.move]);
  const ids = useMemo(() => shownRows.map((row) => row.node.id), [shownRows]);
  const onKeyDown = useCardKeys({ status, ids, rows: shownRows, following, keys });
  const shownTotal = total + countChange(rows, status.id, dnd.move);
  const { setNodeRef } = useDroppable({
    id: columnDropId(status.id),
    data: { type: "column", status: status.id, ids, following } satisfies ColumnData,
  });
  const droppable = !dnd.dragging || dnd.canDrop(status.id);
  const refusal = useId();
  const readOnly = useReadOnly();
  const [adding, setAdding] = useState(false);
  const addInput = useRef<HTMLInputElement>(null);

  let body;
  if (items.isPending) {
    body = (
      <Delayed>
        <div
          aria-label={`Loading items in ${status.name}`}
          className="flex flex-col gap-1.5"
          role="status"
        >
          {Array.from({ length: SKELETON_CARDS }, (_, card) => (
            <SkeletonCard key={card} />
          ))}
        </div>
      </Delayed>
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
      <ItemMarkersProvider markers={markers.byItem}>
        <SortableContext id={status.id} items={ids}
          strategy={dnd.move ? NO_SHIFT : verticalListSortingStrategy}
        >
          {shownRows.map((row) => (
            <SortableCard
              category={status.category}
              key={row.node.id}
              following={following}
              onOpen={onOpenItem}
              people={people}
              row={row}
              status={status.id}
              today={today}
            />
          ))}
        </SortableContext>
        {markers.error ? (
          <ItemMarkersHint className="px-1" error={markers.error} onRetry={markers.retry} />
        ) : null}
        {items.isError ? (
          <ErrorState
            error={items.error}
            onRetry={() =>
              void (isFetchNextPageError
                ? fetchNextPage({ cancelRefetch: false })
                : items.refetch())
            }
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
      </ItemMarkersProvider>
    );
  }

  return (
    <section
      aria-describedby={dnd.dragging && !droppable ? refusal : undefined}
      aria-label={status.name}
      className={cn("flex w-72 shrink-0 flex-col rounded-lane bg-lane", !droppable && "opacity-50")}
      data-droppable={dnd.dragging ? String(droppable) : undefined}
      data-status={status.id}
    >
      <header className="flex h-8 shrink-0 items-center gap-2 px-3">
        <span aria-hidden className="inline-flex shrink-0">
          <StatusMark category={status.category} color={status.color} label={status.name} />
        </span>
        <h2 className="min-w-0 truncate font-medium text-ui">{status.name}</h2>
        {items.isPending ? null : (
          <Count aria-label={`${shownTotal} items`}>{shownTotal.toLocaleString()}</Count>
        )}
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                aria-label={`Add item to ${status.name}`}
                className="-me-1 ms-auto"
                disabled={readOnly}
                onClick={() => {
                  if (adding) addInput.current?.focus();
                  else setAdding(true);
                }}
                size="icon-xs"
                variant="ghost"
              />
            }
          >
            <PlusIcon className="size-3.5" />
          </TooltipTrigger>
          <TooltipPopup>Add item to {status.name}</TooltipPopup>
        </Tooltip>
      </header>
      {dnd.dragging && !droppable ? (
        <p className="sr-only" id={refusal}>
          The workflow does not allow moving this card to {status.name}.
        </p>
      ) : null}
      <div
        className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto px-2 pb-2"
        data-testid="column-cards"
        onKeyDown={onKeyDown}
        ref={setNodeRef}
      >
        {body}
      </div>
      <div className="shrink-0 px-2 pb-2">
        <QuickAdd
          inputRef={addInput}
          onCreated={onCreated}
          onNeedsFields={onNeedsFields}
          onOpenChange={setAdding}
          open={adding}
          projectId={projectId}
          status={status.id}
          statusName={status.name}
        />
      </div>
    </section>
  );
}
