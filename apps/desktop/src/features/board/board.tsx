import { useState } from "react";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { ErrorState, Loading } from "@/features/shell/states";
import type { NodeId, StatusId } from "@/lib/bindings.gen";
import { Column } from "./column";
import { PAGE_SIZE, useBoardColumns } from "./use-board-columns";

/**
 * A project's board: a column for each live status of its workflow, side by side, scrolling
 * sideways when they do not fit. What a click on a card opens is the caller's (the route keeps it
 * in the URL). A project whose quick add cannot be answered by a title alone opens the "New item"
 * dialog, in the status of the column.
 */
export function Board({
  projectId,
  onOpenItem,
  pageSize = PAGE_SIZE,
}: {
  projectId: NodeId;
  onOpenItem: (id: string) => void;
  pageSize?: number;
}) {
  const board = useBoardColumns(projectId);
  const [dialog, setDialog] = useState<{ title: string; status: StatusId } | null>(null);

  if (board.isPending) return <Loading label="Loading board" />;
  if (board.error) {
    return (
      <ErrorState
        error={board.error}
        onRetry={board.refetch}
        title="The board could not be loaded"
      />
    );
  }
  if (!board.hasWorkflow || board.columns.length === 0) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>{board.hasWorkflow ? "No statuses" : "No workflow"}</EmptyTitle>
          <EmptyDescription>
            {board.hasWorkflow
              ? "The workflow of this project has no statuses, so there are no columns to show."
              : "This project has no workflow, so there are no columns to show."}
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }
  return (
    <>
      <div className="flex items-start gap-3 overflow-x-auto pb-2" data-testid="board">
        {board.columns.map((status) => (
          <Column
            key={status.id}
            onNeedsFields={(title, at) => setDialog({ title, status: at })}
            onOpenItem={onOpenItem}
            pageSize={pageSize}
            people={board.people}
            projectId={projectId}
            status={status}
          />
        ))}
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
