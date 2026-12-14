import { createRoute } from "@tanstack/react-router";
import { WorkflowList } from "@/features/settings/workflows/workflow-list";
import { WorkflowPage } from "@/features/settings/workflows/workflow-page";
import { PageHeader } from "@/features/shell/header-bar";
import { settingsRoute } from "../placeholders";

export const settingsWorkflowsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows",
  component: () => (
    <>
      <PageHeader heading={false} name="Workflows" parent={{ name: "Settings", to: "/settings" }} />
      <WorkflowList />
    </>
  ),
});

export const settingsWorkflowRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows/$workflowId",
  component: () => (
    <>
      <PageHeader heading={false} name="Workflows" parent={{ name: "Settings", to: "/settings" }} />
      <WorkflowPage workflowId={settingsWorkflowRoute.useParams().workflowId} />
    </>
  ),
});
