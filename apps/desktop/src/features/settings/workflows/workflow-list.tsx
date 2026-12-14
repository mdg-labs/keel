import { Link } from "@tanstack/react-router";
import { ChevronRightIcon, PencilIcon, PlusIcon, WorkflowIcon } from "lucide-react";
import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { MenuItem } from "@/components/ui/menu";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { HeaderActions } from "@/features/shell/header-bar";
import { EmptyState, ErrorState } from "@/features/shell/states";
import type { Node_Serialize, Workflow_Serialize } from "@/lib/bindings.gen";
import { CreateWorkflowDialog } from "./create-workflow-dialog";
import { RenameWorkflowDialog } from "./rename-workflow-dialog";
import { usedByLine, useWorkflowData } from "./workflow-data";
import { ActionsMenu, LoadingRows } from "./workflow-parts";

/**
 * One workflow as a settings row: the whole row but its menu opens the workflow, and the line under
 * the name says which projects follow it.
 */
function WorkflowRow({
  workflow,
  projects,
  onRename,
}: {
  workflow: Workflow_Serialize;
  projects: readonly Node_Serialize[];
  onRename: (workflow: Workflow_Serialize) => void;
}) {
  const nameId = useId();
  const usedById = useId();
  return (
    <li
      className="flex items-center pr-4 transition-colors hover:bg-accent"
      data-slot="settings-row"
    >
      <Link
        aria-describedby={usedById}
        aria-labelledby={nameId}
        className="flex min-h-11 min-w-0 flex-1 items-center gap-3 py-2 pl-4 outline-hidden focus-visible:ring-2 focus-visible:ring-brand-ring focus-visible:ring-inset"
        params={{ workflowId: workflow.id }}
        to="/settings/workflows/$workflowId"
      >
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate font-medium text-foreground text-ui" id={nameId}>
            {workflow.name}
          </span>
          <span className="truncate text-muted-foreground text-xs" id={usedById}>
            {usedByLine(projects)}
          </span>
        </span>
        <ChevronRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
      </Link>
      <ActionsMenu name={workflow.name}>
        <MenuItem onClick={() => onRename(workflow)}>
          <PencilIcon />
          Rename
        </MenuItem>
      </ActionsMenu>
    </li>
  );
}

/** The workflows of the workspace, each with the projects that follow it. */
export function WorkflowList() {
  const data = useWorkflowData();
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
      <SettingsSection
        description="Open a workflow to change its statuses and the moves between them."
        title="All workflows"
      >
        {data.workflows.map((workflow) => (
          <WorkflowRow
            key={workflow.id}
            onRename={setRenaming}
            projects={data.followers.get(workflow.id) ?? []}
            workflow={workflow}
          />
        ))}
      </SettingsSection>
    );
  }

  return (
    <>
      <HeaderActions>
        <Button onClick={() => setCreating(true)} size="sm">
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
