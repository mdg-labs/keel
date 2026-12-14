import { createRoute } from "@tanstack/react-router";
import { WorkflowList } from "@/features/settings/workflows/workflow-list";
import { WorkflowPage } from "@/features/settings/workflows/workflow-page";
import { useWorkflowData } from "@/features/settings/workflows/workflow-data";
import { PageHeader } from "@/features/shell/header-bar";
import { settingsRoute } from "../placeholders";

export const settingsWorkflowsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows",
  component: () => (
    <>
      <PageHeader name="Workflows" parent={{ name: "Settings", to: "/settings" }} />
      <WorkflowList />
    </>
  ),
});

/**
 * The page of one workflow, named by the workflow in the header bar once the list has loaded. The
 * page is keyed by the workflow so that an open dialog never outlives a change of workflow.
 */
function WorkflowRoute() {
  const { workflowId } = settingsWorkflowRoute.useParams();
  const { workflows } = useWorkflowData();
  const name = workflows.find((workflow) => workflow.id === workflowId)?.name ?? "Workflows";
  return (
    <>
      <PageHeader name={name} parent={{ name: "Settings", to: "/settings" }} />
      <WorkflowPage key={workflowId} workflowId={workflowId} />
    </>
  );
}

export const settingsWorkflowRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows/$workflowId",
  component: WorkflowRoute,
});
