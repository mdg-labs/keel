import { PencilIcon, PlusIcon, WorkflowIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { MenuItem } from "@/components/ui/menu";
import { MissingCategoryBadge } from "@/features/markers/missing-category-alert";
import { MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { HeaderActions } from "@/features/shell/header-bar";
import { EmptyState, ErrorState } from "@/features/shell/states";
import type { Node_Serialize, StatusCategory, Workflow_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { CreateWorkflowDialog } from "./create-workflow-dialog";
import { RenameWorkflowDialog } from "./rename-workflow-dialog";
import { usedByLine, useWorkflowData } from "./workflow-data";
import { LoadingRows } from "./workflow-parts";

/**
 * One workflow as a settings row: the whole row but its menu opens the workflow, and the line under
 * the name says which projects follow it. A workflow that lacks a category (`missing`) carries the
 * warning badge.
 */
function WorkflowRow({
  workflow,
  projects,
  missing,
  onRename,
}: {
  workflow: Workflow_Serialize;
  projects: readonly Node_Serialize[];
  missing: readonly StatusCategory[];
  onRename: (workflow: Workflow_Serialize) => void;
}) {
  const readOnly = useReadOnly();
  return (
    <SettingsRow
      chevron
      control={missing.length > 0 ? <MissingCategoryBadge categories={missing} /> : undefined}
      description={usedByLine(projects)}
      menu={
        <MenuItem disabled={readOnly} onClick={() => onRename(workflow)}>
          <PencilIcon />
          Rename
        </MenuItem>
      }
      menuDisabled={readOnly}
      name={workflow.name}
      params={{ workflowId: workflow.id }}
      to="/settings/workflows/$workflowId"
    />
  );
}

/** The workflows of the workspace, each with the projects that follow it. */
export function WorkflowList() {
  const data = useWorkflowData();
  const markers = useDuplicateMarkers();
  const readOnly = useReadOnly();
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<Workflow_Serialize | null>(null);

  let body;
  if (data.isPending) {
    body = <LoadingRows label="Loading workflows" />;
  } else if (data.error) {
    body = (
      <ErrorState
        error={data.error}
        onRetry={data.refetch}
        title="The workflows could not be loaded"
      />
    );
  } else if (data.workflows.length === 0) {
    body = (
      <EmptyState
        description="This workspace has no workflow yet. Use New workflow to add one."
        icon={WorkflowIcon}
        size="compact"
        title="No workflows"
      />
    );
  } else {
    body = (
      <>
        {markers.error ? (
          <MarkersError
            error={markers.error}
            message="Warnings about the workflows could not be checked."
            onRetry={markers.retry}
          />
        ) : null}
        <SettingsSection
          description="Open a workflow to change its statuses and the moves between them."
          title="All workflows"
        >
          {data.workflows.map((workflow) => (
            <WorkflowRow
              key={workflow.id}
              missing={markers.missing.get(workflow.id) ?? []}
              onRename={setRenaming}
              projects={data.followers.get(workflow.id) ?? []}
              workflow={workflow}
            />
          ))}
        </SettingsSection>
      </>
    );
  }

  return (
    <>
      <HeaderActions>
        <Button disabled={readOnly} onClick={() => setCreating(true)} size="sm">
          <PlusIcon />
          New workflow
        </Button>
      </HeaderActions>
      <SettingsPage
        description="The statuses items move through. Each project follows one workflow."
        title="Workflows"
      >
        {body}
      </SettingsPage>
      <CreateWorkflowDialog onOpenChange={setCreating} open={creating} />
      {renaming ? (
        <RenameWorkflowDialog onClose={() => setRenaming(null)} workflow={renaming} />
      ) : null}
    </>
  );
}
