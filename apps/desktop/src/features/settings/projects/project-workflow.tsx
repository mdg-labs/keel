import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { useWorkflowData } from "@/features/settings/workflows/workflow-data";
import { ErrorState } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { ChangeWorkflowDialog } from "./change-workflow-dialog";

/**
 * The "Workflow" section of a project's settings: the workflow the project follows, with the
 * button that opens the dialog to switch to another one.
 */
export function ProjectWorkflow({ project }: { project: Node_Serialize }) {
  const data = useWorkflowData();
  const [open, setOpen] = useState(false);

  let body;
  if (data.isPending) {
    body = <Skeleton aria-label="Loading the workflow" className="h-9 w-64" role="status" />;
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
      <div className="flex items-center gap-3">
        {workflow ? (
          <Link
            className="font-medium text-sm underline-offset-4 hover:underline"
            params={{ workflowId: workflow.id }}
            to="/settings/workflows/$workflowId"
          >
            {workflow.name}
          </Link>
        ) : (
          <span className="text-muted-foreground text-sm">No workflow</span>
        )}
        <Button onClick={() => setOpen(true)} size="sm" variant="outline">
          Change workflow…
        </Button>
      </div>
    );
  }

  return (
    <section aria-labelledby="project-workflow" className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 className="font-medium text-base" id="project-workflow">
          Workflow
        </h2>
        <p className="text-muted-foreground text-sm">
          The statuses an item of this project can have, and the moves between them.
        </p>
      </div>
      {body}
      {open ? <ChangeWorkflowDialog onClose={() => setOpen(false)} project={project} /> : null}
    </section>
  );
}
