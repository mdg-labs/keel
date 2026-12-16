import { PencilIcon, PlusIcon, WorkflowIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { MissingCategoryAlert } from "@/features/markers/missing-category-alert";
import { MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { HeaderActions } from "@/features/shell/header-bar";
import { EmptyState, ErrorState } from "@/features/shell/states";
import type { StatusCategory, Status_Serialize, WorkflowId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { DeleteStatusDialog } from "./delete-status-dialog";
import { RenameWorkflowDialog } from "./rename-workflow-dialog";
import { StatusDialog } from "./status-dialog";
import { StatusRow } from "./status-row";
import { TransitionsSection } from "./transitions";
import { liveStatuses, usedByLine, useWorkflowData } from "./workflow-data";
import { LoadingRows } from "./workflow-parts";

type Dialog =
  | { kind: "add"; category?: StatusCategory }
  | { kind: "rename-status"; status: Status_Serialize }
  | { kind: "delete-status"; status: Status_Serialize }
  | { kind: "rename-workflow" };

/**
 * The page of one workflow: its name, the projects that follow it and its live statuses in order,
 * with the controls to add, rename, recategorize, reorder and delete them, then the moves allowed
 * between them.
 */
export function WorkflowPage({ workflowId }: { workflowId: WorkflowId }) {
  const data = useWorkflowData();
  const duplicates = useDuplicateMarkers();
  const readOnly = useReadOnly();
  const [dialog, setDialog] = useState<Dialog | null>(null);

  if (data.isPending) {
    return <LoadingRows label="Loading the workflow" />;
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
      <EmptyState
        description="This workspace has no such workflow."
        icon={WorkflowIcon}
        title="Workflow not found"
      />
    );
  }

  const statuses = liveStatuses(workflow);

  return (
    <>
      <HeaderActions>
        <Button
          disabled={readOnly}
          onClick={() => setDialog({ kind: "rename-workflow" })}
          size="sm"
          variant="outline"
        >
          <PencilIcon />
          Rename workflow
        </Button>
      </HeaderActions>
      <SettingsPage
        description={usedByLine(data.followers.get(workflow.id) ?? [])}
        title={workflow.name}
      >
        {duplicates.error ? (
          <MarkersError
            error={duplicates.error}
            message="Warnings about this workflow could not be checked."
            onRetry={duplicates.retry}
          />
        ) : null}
        <MissingCategoryAlert
          categories={duplicates.missing.get(workflow.id) ?? []}
          onAdd={(category) => setDialog({ kind: "add", category })}
        />
        <SettingsSection
          action={
            <Button
              disabled={readOnly}
              onClick={() => setDialog({ kind: "add" })}
              size="sm"
              variant="outline"
            >
              <PlusIcon />
              Add status
            </Button>
          }
          description="An item has one of these statuses; move them to change their order."
          title="Statuses"
        >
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
        </SettingsSection>
        <TransitionsSection statuses={statuses} workflow={workflow} />
      </SettingsPage>
      {dialog?.kind === "add" ? (
        <StatusDialog
          initialCategory={dialog.category}
          onClose={() => setDialog(null)}
          workflowId={workflow.id}
        />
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
    </>
  );
}
