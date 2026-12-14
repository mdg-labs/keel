import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { LinkRow, RowsSkeleton } from "@/features/settings/settings-parts";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { useWorkflowData } from "@/features/settings/workflows/workflow-data";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { ChangeWorkflowDialog } from "./change-workflow-dialog";

/**
 * The "Workflow" section of a project's settings: the workflow the project follows, linked to its
 * page, with the button that opens the dialog to switch to another one.
 */
export function ProjectWorkflow({ project }: { project: Node_Serialize }) {
  const data = useWorkflowData();
  const [open, setOpen] = useState(false);

  const change = (
    <Button onClick={() => setOpen(true)} size="sm" variant="outline">
      Change workflow…
    </Button>
  );

  let body;
  if (data.isPending) {
    body = (
      <Delayed>
        <RowsSkeleton label="Loading the workflow" rows={1} />
      </Delayed>
    );
  } else if (data.error) {
    body = (
      <ErrorState
        error={data.error}
        onRetry={data.refetch}
        title="The workflow could not be loaded"
      />
    );
  } else {
    const workflow = data.workflows.find((candidate) => candidate.id === project.workflow);
    body = (
      <SettingsSection
        description="The statuses an item of this project can have, and the moves between them."
        title="Workflow"
      >
        {workflow ? (
          <LinkRow
            control={change}
            link={(props) => (
              <Link {...props} params={{ workflowId: workflow.id }} to="/settings/workflows/$workflowId">
                {workflow.name}
              </Link>
            )}
            name={workflow.name}
          />
        ) : (
          <SettingsRow control={change} name="No workflow" />
        )}
      </SettingsSection>
    );
  }

  return (
    <>
      {body}
      {open ? <ChangeWorkflowDialog onClose={() => setOpen(false)} project={project} /> : null}
    </>
  );
}
