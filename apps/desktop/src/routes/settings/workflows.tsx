import { createRoute } from "@tanstack/react-router";
import { WorkflowList } from "@/features/settings/workflows/workflow-list";
import { WorkflowPage } from "@/features/settings/workflows/workflow-page";
import { settingsRoute } from "../placeholders";

export const settingsWorkflowsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows",
  component: WorkflowList,
});

export const settingsWorkflowRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows/$workflowId",
  component: () => <WorkflowPage workflowId={settingsWorkflowRoute.useParams().workflowId} />,
});
