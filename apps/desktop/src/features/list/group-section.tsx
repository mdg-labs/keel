import { ChevronDownIcon, PlusIcon } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import {
  AvatarStack,
  Count,
  KindIcon,
  PriorityMark,
  StatusMark,
} from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { ItemMarkersHint, ItemMarkersProvider } from "@/features/markers/marker-badge";
import { useItemMarkers } from "@/features/markers/use-item-markers";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { NodeId, Filter_Deserialize, SortSpec_Deserialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import type { CellContext } from "./columns";
import { type CreatePreset, type Group, type GroupMark } from "./groups";
import { ListRow } from "./list-row";
import { QuickAddRow } from "./quick-add-row";
import { LINE_GRID } from "./row-layout";
import { SkeletonRows } from "./skeleton-rows";
import { useItemPages } from "./use-item-pages";

/** What a group's quick add row needs from the list: the project and what to do with the result. */
export type GroupAdd = {
  projectId: NodeId;
  onCreated: (id: string, title: string) => void;
  onNeedsFields: (title: string, preset?: CreatePreset) => void;
};

function MarkOf({ mark }: { mark: GroupMark }) {
  switch (mark.type) {
    case "status":
      return (
        <StatusMark
          category={mark.status.category}
          color={mark.status.color}
          label={mark.status.name}
        />
      );
    case "priority":
      return <PriorityMark priority={mark.priority} />;
    case "person":
      return <AvatarStack people={mark.person ? [mark.person] : []} />;
    case "kind":
      return <KindIcon kind={mark.kind} />;
  }
}

/**
 * One group of a grouped list: a sticky header row with the group's mark and name, how many items
 * the core says it holds (not how many are loaded) and an add button, its rows a page at a time
 * with "Load more", and an "Add item" row (and the header's button) when a new item can belong to
 * the group; nothing at all while the group is empty. Each group is
 * its own query, so a group's pages never mix with another's. Collapsing hides the rows on this
 * device and changes no query.
 */
export function GroupSection({
  group,
  filter,
  sort,
  pageSize,
  context,
  openItem,
  onOpenItem,
  collapsed,
  onToggleCollapsed,
  add,
}: {
  group: Group;
  filter: Filter_Deserialize;
  sort: readonly SortSpec_Deserialize[];
  pageSize: number;
  context: CellContext;
  /** The item whose detail panel is open, if one is. */
  openItem?: string;
  onOpenItem: (id: string) => void;
  collapsed: boolean;
  onToggleCollapsed: () => void;
  add: GroupAdd;
}) {
  const { label } = group;
  const readOnly = useReadOnly();
  const items = useItemPages(filter, sort, pageSize);
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = items;
  const pageIds = useMemo(
    () => (items.data?.pages ?? []).map((loaded) => loaded.rows.map((row) => row.node.id)),
    [items.data],
  );
  const markers = useItemMarkers(pageIds);
  const addRow = useRef<HTMLInputElement>(null);
  // The header's add button on a collapsed group opens it first; the row exists once it has.
  const focusAdd = useRef(false);
  useEffect(() => {
    if (!collapsed && focusAdd.current && addRow.current) {
      focusAdd.current = false;
      addRow.current.focus();
    }
  });

  if (items.isPending) {
    return (
      <Delayed>
        <div aria-label={`Loading ${label}`} role="status">
          <SkeletonRows count={2} />
        </div>
      </Delayed>
    );
  }
  if (items.isError && items.data === undefined) {
    return (
      <div role="rowgroup">
        <div className={cn(LINE_GRID, "border-b")} role="row">
          <div className="col-span-full" role="cell">
            <ErrorState
              error={items.error}
              onRetry={() => void items.refetch()}
              title={`The items of ${label} could not be loaded`}
            />
          </div>
        </div>
      </div>
    );
  }
  if (total === 0 && rows.length === 0) return null;
  return (
    <div aria-label={label} data-testid="list-group" role="rowgroup">
      <div
        className="sticky top-7 z-10 flex h-8 items-center gap-2 border-b bg-surface-sunken px-3 text-ui"
        role="row"
      >
        <div className="flex min-w-0 flex-1 items-center gap-2" role="cell">
          <button
            aria-expanded={!collapsed}
            aria-label={`${collapsed ? "Expand" : "Collapse"} ${label}`}
            className="-ms-1 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-md outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
            onClick={onToggleCollapsed}
            type="button"
          >
            <ChevronDownIcon
              aria-hidden
              className={cn("size-3.5 text-muted-foreground", collapsed && "-rotate-90")}
            />
          </button>
          {group.mark ? (
            <span aria-hidden className="inline-flex shrink-0">
              <MarkOf mark={group.mark} />
            </span>
          ) : null}
          <h3 className="min-w-0 truncate font-medium">{label}</h3>
          <Count aria-label={`${total} items`}>{total.toLocaleString()}</Count>
        </div>
        {group.takesNewItems ? (
          <div className="shrink-0" role="cell">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    aria-label={`Add item to ${label}`}
                    disabled={readOnly}
                    onClick={() => {
                      if (collapsed) {
                        focusAdd.current = true;
                        onToggleCollapsed();
                      } else {
                        addRow.current?.focus();
                      }
                    }}
                    size="icon-xs"
                    variant="ghost"
                  />
                }
              >
                <PlusIcon className="size-3.5" />
              </TooltipTrigger>
              <TooltipPopup>Add item to {label}</TooltipPopup>
            </Tooltip>
          </div>
        ) : null}
      </div>
      {collapsed ? null : (
        <>
          <ItemMarkersProvider markers={markers.byItem}>
            {rows.map((row) => (
              <ListRow
                context={context}
                grouped
                key={row.node.id}
                onOpenItem={onOpenItem}
                row={row}
                selected={row.node.id === openItem}
              />
            ))}
          </ItemMarkersProvider>
          {items.isError || hasNextPage || markers.error ? (
            <div className={cn(LINE_GRID, "border-b py-1")} role="row">
              <div className="col-span-full" role="cell">
                {markers.error ? (
                  <ItemMarkersHint error={markers.error} onRetry={markers.retry} />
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
                  // Not while the loaded pages are being refreshed: the next page would be added to
                  // the pages from before the change.
                  <Button
                    disabled={isFetching}
                    onClick={() => void fetchNextPage({ cancelRefetch: false })}
                    size="xs"
                    variant="ghost"
                  >
                    {isFetchingNextPage
                      ? "Loading more…"
                      : `Load more in ${label} (${rows.length.toLocaleString()} of ${total.toLocaleString()})`}
                  </Button>
                ) : null}
              </div>
            </div>
          ) : null}
          {group.takesNewItems ? (
            <QuickAddRow
              inputRef={addRow}
              label={`New task title in ${label}`}
              submitLabel={`Add task in ${label}`}
              onCreated={add.onCreated}
              onNeedsFields={add.onNeedsFields}
              preset={group.preset}
              projectId={add.projectId}
            />
          ) : null}
        </>
      )}
    </div>
  );
}
