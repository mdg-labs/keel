import { Columns3Icon, FunnelXIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { type Condition, itemsFilter, localToday } from "@/features/filters/ast";
import { useHiddenNotice } from "@/features/filters/hidden-notice";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { useItemPages } from "@/features/list/use-item-pages";
import { EmptyState, ErrorState, Loading } from "@/features/shell/states";
import type { NodeId, Query_Deserialize, StatusId } from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { transitionAllowed } from "@/features/items/editors/status";
import { Column } from "./column";
import { BoardDnd } from "./dnd/board-dnd";
import type { BoardKeys } from "./keyboard";
import { columnFilter, PAGE_SIZE, RANK_ORDER, useBoardColumns } from "./use-board-columns";

const NO_CONDITIONS: readonly Condition[] = [];

/**
 * Counts what the filter bar's conditions match in the whole project, so that a board whose
 * columns are all empty because of the conditions can say so, and a query the core refuses is
 * shown once instead of in every column. It asks nothing while there are no conditions.
 */
function useMatchCount(projectId: NodeId, conditions: readonly Condition[], today: string) {
  const filtered = conditions.length > 0;
  const count = useItemPages(
    itemsFilter(projectId, filtered ? conditions : [], today),
    [{ key: { type: "rank" }, direction: "ascending" }],
    1,
    filtered,
  );
  return filtered ? count : null;
}

/**
 * A project's board: a lane for each live status of its workflow, side by side, filling the pane's
 * height and scrolling sideways when they do not fit. What a click on a card opens, the filter bar's conditions and
 * what clears them are the caller's (the route keeps them in the URL). A project whose quick add
 * cannot be answered by a title alone opens the "New item" dialog, in the status of the column.
 * The cards take the keyboard (`useCardKeys`), and what a move or a refusal means for assistive
 * technology is announced in a live region.
 */
export function Board({
  projectId,
  onOpenItem,
  conditions = NO_CONDITIONS,
  onClearFilters = () => {},
  today,
  pageSize = PAGE_SIZE,
}: {
  projectId: NodeId;
  onOpenItem: (id: string) => void;
  conditions?: readonly Condition[];
  onClearFilters?: () => void;
  /** The local calendar day the relative date conditions count from; now by default. */
  today?: string;
  pageSize?: number;
}) {
  const day = today ?? localToday();
  const board = useBoardColumns(projectId);
  const matches = useMatchCount(projectId, conditions, day);
  const hidden = useHiddenNotice(projectId, conditions, day, onClearFilters);
  const [dialog, setDialog] = useState<{ title: string; status: StatusId } | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const { columns, transitions } = board;
  const keys = useMemo<BoardKeys>(
    () => ({
      shift: (from, direction) => {
        const to = columns[columns.findIndex((status) => status.id === from) + direction] ?? null;
        return { to, allowed: to !== null && transitionAllowed(transitions, from, to.id) };
      },
      // The end of the column as the core has it now: how many cards match, then the last of them.
      lastOf: async (status) => {
        const filter = columnFilter(projectId, conditions, day, status);
        const at = (offset: number): Query_Deserialize => ({
          type: "items",
          filter,
          sort: RANK_ORDER,
          page: { limit: 1, offset },
        });
        const { total } = await ask(at(0), "items");
        if (total === 0) return null;
        return (await ask(at(total - 1), "items")).rows[0]?.node.id ?? null;
      },
      announce: setAnnouncement,
    }),
    [columns, transitions, projectId, conditions, day],
  );

  if (board.isPending || matches?.isPending) {
    return (
      <div className="p-3">
        <Loading label="Loading board" />
      </div>
    );
  }
  if (board.error) {
    return (
      <div className="p-3">
        <ErrorState
          error={board.error}
          onRetry={board.refetch}
          title="The board could not be loaded"
        />
      </div>
    );
  }
  if (matches?.isError && matches.data === undefined) {
    return (
      <div className="p-3">
        <ErrorState
          error={matches.error}
          onRetry={() => void matches.refetch()}
          title="The board could not be loaded"
        />
      </div>
    );
  }
  if (!board.hasWorkflow || board.columns.length === 0) {
    return (
      <EmptyState
        description={
          board.hasWorkflow
            ? "The workflow of this project has no statuses, so there are no columns to show."
            : "This project has no workflow, so there are no columns to show."
        }
        icon={Columns3Icon}
        title={board.hasWorkflow ? "No statuses" : "No workflow"}
      />
    );
  }
  return (
    <>
      {matches && matches.total === 0 ? (
        <div className="shrink-0">
          <EmptyState
            action={
              <Button onClick={onClearFilters} size="sm" variant="outline">
                Clear filters
              </Button>
            }
            description="No epic, task or subtask matches the filters."
            icon={FunnelXIcon}
            size="compact"
            title="No items match"
          />
        </div>
      ) : null}
      {hidden.notice}
      <BoardDnd
        columns={board.columns}
        // The new status may make the filter bar's conditions hide the card, as for one just added.
        onMoved={(move) => void hidden.onMoved(move.id, move.row.node.title)}
        people={board.people}
        today={day}
        transitions={board.transitions}
      >
        <div className="flex min-h-0 flex-1 gap-3 overflow-x-auto p-3" data-testid="board">
          {board.columns.map((status) => (
            <Column
              conditions={conditions}
              key={status.id}
              keys={keys}
              onCreated={(id, title) => void hidden.onCreated(id, title)}
              onNeedsFields={(title, at) => setDialog({ title, status: at })}
              onOpenItem={onOpenItem}
              pageSize={pageSize}
              people={board.people}
              projectId={projectId}
              status={status}
              today={day}
            />
          ))}
        </div>
      </BoardDnd>
      <div aria-atomic="true" aria-live="polite" className="sr-only" data-testid="board-announcer">
        {announcement}
      </div>
      <CreateItemDialog
        initialStatus={dialog?.status}
        initialTitle={dialog?.title}
        onOpenChange={(open) => {
          if (!open) setDialog(null);
        }}
        open={dialog !== null}
        projectId={projectId}
      />
    </>
  );
}
