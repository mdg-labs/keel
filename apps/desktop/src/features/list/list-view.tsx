import { ArrowDownIcon, ArrowUpIcon, FunnelXIcon, InboxIcon } from "lucide-react";
import { type ReactElement, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Alert, AlertAction, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { type Condition, itemsFilter, localToday } from "@/features/filters/ast";
import { useHiddenNotice } from "@/features/filters/hidden-notice";
import type { GroupBy } from "@/features/filters/url";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import { useItemLookups } from "@/features/items/lookups";
import { ItemMarkersHint, ItemMarkersProvider } from "@/features/markers/marker-badge";
import { useItemMarkers } from "@/features/markers/use-item-markers";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { type Column, COLUMNS } from "./columns";
import { GroupSection } from "./group-section";
import {
  assigneeGroups,
  type CreatePreset,
  type Group,
  kindGroups,
  parentGroups,
  priorityGroups,
  statusGroups,
  useParentCandidates,
} from "./groups";
import { useRowKeyboard } from "./keyboard";
import { ListRow } from "./list-row";
import { DEFAULT_SORT, isManualOrder, type ListSort, nextSorts, toSortSpecs } from "./list-search";
import { readCollapsed, readScroll, storeCollapsed, storeScroll } from "./list-state";
import { QuickAddRow } from "./quick-add-row";
import { SortableRows } from "./reorder/sortable-rows";
import { useReorder } from "./reorder/use-reorder";
import { LINE_GRID } from "./row-layout";
import { SkeletonRows } from "./skeleton-rows";
import { PAGE_SIZE, useItemPages } from "./use-item-pages";

const SKELETON_ROWS = 8;

/** The icon of an icon-only column header, with a tooltip naming the column. */
function IconHeader({ column, trigger }: { column: Column; trigger?: ReactElement }) {
  const Icon = column.icon;
  if (!Icon) return null;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          trigger ?? (
            <span
              aria-label={column.header}
              className="inline-flex size-6 cursor-default items-center justify-center rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
              role="img"
              tabIndex={0}
            />
          )
        }
      >
        <Icon aria-hidden className="size-3.5" />
      </TooltipTrigger>
      <TooltipPopup>{column.header}</TooltipPopup>
    </Tooltip>
  );
}

/**
 * The column-name line: 28 px, Small and muted, sticky at the top of the pane. A sortable name is
 * a button that cycles the sort, and its cell carries `aria-sort`; without `onSortsChange` (while
 * the list loads) the names are plain.
 */
function HeaderLine({
  sorts,
  onSortsChange,
}: {
  sorts?: readonly ListSort[];
  onSortsChange?: (sorts: ListSort[]) => void;
}) {
  const first = sorts?.[0] ?? DEFAULT_SORT;
  return (
    <div
      className={cn(
        LINE_GRID,
        "sticky top-0 z-20 h-7 border-b bg-background text-muted-foreground text-xs",
      )}
      role="row"
    >
      {COLUMNS.map((column) => {
        const sortKey = column.sort;
        const active = sorts && sortKey === first.column ? first.direction : null;
        const cycle =
          sortKey && sorts && onSortsChange
            ? () => onSortsChange(nextSorts(sorts, sortKey))
            : null;
        let content: ReactNode = column.header;
        if (column.icon) {
          content = (
            <IconHeader
              column={column}
              trigger={
                cycle ? (
                  <Button
                    aria-label={column.header}
                    className="-ms-1 text-muted-foreground hover:text-foreground"
                    onClick={cycle}
                    size="xs"
                    variant="ghost"
                  />
                ) : undefined
              }
            />
          );
        } else if (cycle) {
          content = (
            <Button
              className="-ms-2 text-muted-foreground hover:text-foreground"
              onClick={cycle}
              size="xs"
              variant="ghost"
            >
              {column.header}
              {active === "ascending" ? <ArrowUpIcon aria-hidden /> : null}
              {active === "descending" ? <ArrowDownIcon aria-hidden /> : null}
            </Button>
          );
        }
        return (
          <div
            aria-sort={active ?? (sortKey ? "none" : undefined)}
            className={column.zone}
            key={column.id}
            role="columnheader"
          >
            {content}
          </div>
        );
      })}
    </div>
  );
}

/** What stands in for the list while it loads: the column names at once, skeleton rows after 200 ms. */
function LoadingRows() {
  return (
    <div className="@container min-h-0 flex-1 overflow-hidden">
      <div role="table">
        <HeaderLine />
      </div>
      <Delayed>
        <div aria-label="Loading items" role="status">
          <SkeletonRows count={SKELETON_ROWS} />
        </div>
      </Delayed>
    </div>
  );
}

/** A failure that stands for the whole list. */
function ListError({
  title,
  error,
  onRetry,
}: {
  title: string;
  error: { message: string };
  onRetry: () => void;
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ErrorState error={error} onRetry={onRetry} size="view" title={title} />
    </div>
  );
}

const NO_CONDITIONS: readonly Condition[] = [];

/**
 * A project's epics, tasks and subtasks as rows (docs/design.md section 6.3) under a sortable
 * column-name line, filling the pane below the toolbar and scrolling inside it. Pages load as the
 * end of the loaded rows is reached. The sort, the filter bar's conditions, the grouping, the
 * item whose panel is open and what a click on a row opens are the caller's (the route keeps them
 * in the URL).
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
  openItem,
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
  /** The item whose detail panel is open: its row is shown as selected. */
  openItem?: string;
  onOpenItem: (id: string) => void;
  /** Told how many items match the conditions once that is known, and `null` while it is not. */
  onTotal?: (total: number | null) => void;
  pageSize?: number;
}) {
  const day = today ?? localToday();
  const readOnly = useReadOnly();
  const grouped = group !== null;
  const lookups = useItemLookups();
  const workflow = useDetailLookups(projectId);
  const candidates = useParentCandidates(projectId, group === "parent");
  const sort = toSortSpecs(sorts);
  const filter = itemsFilter(projectId, conditions, day);
  const items = useItemPages(filter, sort, grouped ? 1 : pageSize);
  // A grouped list's rows are the groups' own, which read their markers themselves.
  const pageIds = useMemo(
    () => (grouped ? [] : (items.data?.pages ?? []).map((loaded) => loaded.rows.map((row) => row.node.id))),
    [grouped, items.data],
  );
  const markers = useItemMarkers(pageIds);
  const reorder = useReorder();
  const manual = !grouped && isManualOrder(sorts);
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
  const addRow = useRef<HTMLInputElement>(null);
  const { tableRef, onKeyDown } = useRowKeyboard(scroller, openItem);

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

  // The groups that are collapsed on this device; only the project they were kept for applies.
  const [kept, setKept] = useState({ projectId, groups: readCollapsed(projectId) });
  const collapsed = kept.projectId === projectId ? kept.groups : readCollapsed(projectId);
  function toggleCollapsed(id: string) {
    const next = new Set(collapsed);
    if (!next.delete(id)) next.add(id);
    storeCollapsed(projectId, next);
    setKept({ projectId, groups: next });
  }

  // The "New item" dialog, open with the title and the group's preset a quick add handed over.
  // The dialog starts on the preset's status, kind, parent, priority and assignees.
  const [dialog, setDialog] = useState<{ title: string; preset?: CreatePreset } | null>(null);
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
      <ListError
        error={items.error}
        onRetry={() => void items.refetch()}
        title="The items could not be loaded"
      />
    );
  }
  if (lookups.error) {
    return (
      <ListError
        error={lookups.error}
        onRetry={lookups.refetch}
        title="The statuses and people could not be loaded"
      />
    );
  }
  if (workflow.error) {
    return (
      <ListError
        error={workflow.error}
        onRetry={workflow.refetch}
        title="The project's workflow could not be loaded"
      />
    );
  }
  if (candidates.isError) {
    return (
      <ListError
        error={candidates.error}
        onRetry={() => void candidates.refetch()}
        title="The parents to group by could not be loaded"
      />
    );
  }
  const empty = total === 0 && rows.length === 0;
  const loadedRows = items.data?.pages.reduce((count, loaded) => count + loaded.rows.length, 0) ?? 0;
  const lastLoaded = items.data?.pages.at(-1)?.rows.at(-1)?.node.id ?? null;
  const context = {
    statuses: lookups.statuses,
    people: lookups.people,
    workflow: workflow.workflow,
    workflowStatuses: workflow.statuses,
    today: day,
  };
  let groups: Group[] = [];
  if (group === "status") groups = statusGroups(workflow.statuses);
  if (group === "assignee") groups = assigneeGroups(lookups.people);
  if (group === "priority") groups = priorityGroups();
  if (group === "kind") groups = kindGroups();
  if (group === "parent") groups = parentGroups(projectId, candidates.data?.rows ?? []);
  const unlisted = candidates.data ? Math.max(0, candidates.data.total - candidates.data.rows.length) : 0;
  const add = {
    projectId,
    onCreated: (id: string, title: string) => void hidden.onCreated(id, title),
    onNeedsFields: (title: string, preset?: CreatePreset) => setDialog({ title, preset }),
  };

  // One tree for the empty and the filled list: the first item added from the "Add item" row turns
  // the one into the other, and the row (its focus and its next title) has to survive that.
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {reorder.error === null ? null : (
        <Alert variant="error">
          <AlertDescription>
            <p>The row could not be moved.</p>
            <p>{reorder.error}</p>
          </AlertDescription>
          <AlertAction>
            <Button onClick={reorder.dismissError} size="xs" variant="outline">
              Dismiss
            </Button>
          </AlertAction>
        </Alert>
      )}
      {manual || empty ? null : (
        <p className="px-3 py-1.5 text-muted-foreground text-xs">
          Rows can be dragged into place only in manual order: sort by Key, ascending, and turn
          grouping off.
        </p>
      )}
      {group === "assignee" ? (
        <p className="px-3 py-1.5 text-muted-foreground text-xs">
          An item with several assignees is listed under each of them.
        </p>
      ) : null}
      {unlisted > 0 ? (
        <p className="px-3 py-1.5 text-muted-foreground text-xs">
          Only the first {candidates.data?.rows.length.toLocaleString()} epics and tasks are
          offered as parents; the items under the others are not listed.
        </p>
      ) : null}
      <div
        className="@container flex min-h-0 flex-1 flex-col"
        data-testid="list-scroller"
        onScroll={(event) => {
          const top = event.currentTarget.scrollTop;
          window.clearTimeout(saveTimer.current);
          saveTimer.current = window.setTimeout(() => storeScroll(projectId, top), 200);
        }}
        ref={scroller}
        // The list fills the pane and scrolls inside it, and the scrolling is what loads the next
        // page, so it does not wait for a stylesheet.
        style={{ overflow: "auto" }}
      >
        {empty ? (
          conditions.length > 0 ? (
            <EmptyState
              action={
                <Button onClick={onClearFilters} size="sm" variant="outline">
                  Clear filters
                </Button>
              }
              description="No epic, task or subtask matches the filters."
              icon={FunnelXIcon}
              title="No items match"
            />
          ) : (
            <EmptyState
              action={
                <Button
                  disabled={readOnly}
                  onClick={() => addRow.current?.focus()}
                  size="sm"
                  variant="outline"
                >
                  Add item
                </Button>
              }
              description="This project has no epics, tasks or subtasks."
              icon={InboxIcon}
              title="No items yet"
            />
          )
        ) : null}
        <ItemMarkersProvider markers={markers.byItem}>
          <div
            aria-label="Items"
            className="shrink-0"
            onKeyDown={onKeyDown}
            ref={tableRef}
            role="table"
          >
            {empty ? null : <HeaderLine onSortsChange={onSortsChange} sorts={sorts} />}
            {grouped
              ? groups.map((entry) => (
                  <GroupSection
                    add={add}
                    collapsed={collapsed.has(entry.id)}
                    context={context}
                    filter={itemsFilter(projectId, conditions, day, [entry.filter])}
                    group={entry}
                    key={entry.id}
                    onOpenItem={onOpenItem}
                    onToggleCollapsed={() => toggleCollapsed(entry.id)}
                    openItem={openItem}
                    pageSize={pageSize}
                    sort={sort}
                  />
                ))
              : manual
                ? (
                  <SortableRows
                    context={context}
                    filter={filter}
                    hasMore={hasNextPage}
                    lastLoaded={lastLoaded}
                    loaded={loadedRows}
                    onOpenItem={onOpenItem}
                    openItem={openItem}
                    reorder={reorder}
                    rows={rows}
                    sort={sort}
                  />
                )
                : rows.map((row) => (
                  <ListRow
                    context={context}
                    key={row.node.id}
                    onOpenItem={onOpenItem}
                    row={row}
                    selected={row.node.id === openItem}
                  />
                ))}
            <QuickAddRow
              inputRef={addRow}
              onCreated={add.onCreated}
              onNeedsFields={add.onNeedsFields}
              projectId={projectId}
            />
          </div>
        </ItemMarkersProvider>
        <div aria-hidden className="h-px shrink-0" ref={sentinel} />
      </div>
      {hidden.notice}
      <div className="flex items-center gap-3 px-3 text-muted-foreground text-xs empty:hidden">
        {isFetchingNextPage && !empty ? <span>Loading more&hellip;</span> : null}
        {markers.error ? <ItemMarkersHint error={markers.error} onRetry={markers.retry} /> : null}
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
      </div>
      <CreateItemDialog
        initialAssignees={dialog?.preset?.assignees}
        initialKind={dialog?.preset?.kind === "project" ? undefined : dialog?.preset?.kind}
        initialParent={dialog?.preset?.parent}
        initialPriority={dialog?.preset?.priority}
        initialStatus={dialog?.preset?.status}
        initialTitle={dialog?.title}
        onOpenChange={(open) => {
          if (!open) setDialog(null);
        }}
        open={dialog !== null}
        projectId={projectId}
      />
    </div>
  );
}
