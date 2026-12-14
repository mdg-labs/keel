import { Link } from "@tanstack/react-router";
import { ArrowLeftIcon, PencilIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { ErrorState } from "@/features/shell/states";
import type { Status_Serialize, WorkflowId } from "@/lib/bindings.gen";
import { DeleteStatusDialog } from "./delete-status-dialog";
import { RenameWorkflowDialog } from "./rename-workflow-dialog";
import { StatusDialog } from "./status-dialog";
import { StatusRow } from "./status-row";
import { TransitionsSection } from "./transitions";
import { liveStatuses, useWorkflowData } from "./workflow-data";

type Dialog =
  | { kind: "add" }
  | { kind: "rename-status"; status: Status_Serialize }
  | { kind: "delete-status"; status: Status_Serialize }
  | { kind: "rename-workflow" };

function BackLink() {
  return (
    <Button render={<Link to="/settings/workflows" />} size="sm" variant="ghost">
      <ArrowLeftIcon />
      Workflows
    </Button>
  );
}

/**
 * The page of one workflow: its name, the projects that follow it and its live statuses in order,
 * with the controls to add, rename, recategorize, reorder and delete them.
 */
export function WorkflowPage({ workflowId }: { workflowId: WorkflowId }) {
  const data = useWorkflowData();
  const duplicates = useDuplicateMarkers();
  const [dialog, setDialog] = useState<Dialog | null>(null);

  if (data.isPending) {
    return (
      <div aria-label="Loading the workflow" className="flex flex-col gap-3" role="status">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  }
  if (data.error) {
    return (
      <ErrorState
        error={data.error}
        onRetry={data.refetch}
        title="The workflow could not be loaded"
      />
    );
  }
  const workflow = data.workflows.find((candidate) => candidate.id === workflowId);
  if (!workflow) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Workflow not found</EmptyTitle>
          <EmptyDescription>This workspace has no such workflow.</EmptyDescription>
        </EmptyHeader>
        <BackLink />
      </Empty>
    );
  }

  const statuses = liveStatuses(workflow);
  const projects = data.followers.get(workflow.id) ?? [];

  return (
    <section className="flex flex-col gap-4">
      <div>
        <BackLink />
      </div>
      <div className="flex items-center justify-between gap-3">
        <h1 className="font-heading font-semibold text-xl">{workflow.name}</h1>
        <Button onClick={() => setDialog({ kind: "rename-workflow" })} size="sm" variant="outline">
          <PencilIcon />
          Rename workflow
        </Button>
      </div>
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className="text-muted-foreground">Followed by</span>
        {projects.length === 0 ? (
          <span className="text-muted-foreground">No project follows this workflow</span>
        ) : (
          projects.map((project) => (
            <Badge key={project.id} variant="outline">
              {project.key} {project.title}
            </Badge>
          ))
        )}
      </div>
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-medium text-base">Statuses</h2>
        <Button onClick={() => setDialog({ kind: "add" })} size="sm">
          <PlusIcon />
          Add status
        </Button>
      </div>
      {duplicates.error ? (
        <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
      ) : null}
      <ul className="rounded-lg border">
        {statuses.map((status, index) => (
          <StatusRow
            duplicate={duplicates.statuses.has(status.id)}
            index={index}
            key={status.id}
            onDelete={(target) => setDialog({ kind: "delete-status", status: target })}
            onRename={(target) => setDialog({ kind: "rename-status", status: target })}
            statuses={statuses}
          />
        ))}
      </ul>
      <TransitionsSection statuses={statuses} workflow={workflow} />
      {dialog?.kind === "add" ? (
        <StatusDialog onClose={() => setDialog(null)} workflowId={workflow.id} />
      ) : null}
      {dialog?.kind === "rename-status" ? (
        <StatusDialog
          onClose={() => setDialog(null)}
          status={dialog.status}
          workflowId={workflow.id}
        />
      ) : null}
      {dialog?.kind === "delete-status" ? (
        <DeleteStatusDialog
          onClose={() => setDialog(null)}
          others={statuses.filter((status) => status.id !== dialog.status.id)}
          status={dialog.status}
        />
      ) : null}
      {dialog?.kind === "rename-workflow" ? (
        <RenameWorkflowDialog onClose={() => setDialog(null)} workflow={workflow} />
      ) : null}
    </section>
  );
}
