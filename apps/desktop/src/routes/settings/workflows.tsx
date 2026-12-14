import { createRoute } from "@tanstack/react-router";
import { WorkflowList } from "@/features/settings/workflows/workflow-list";
import { WorkflowPage } from "@/features/settings/workflows/workflow-page";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { settingsRoute } from "../placeholders";

export const settingsWorkflowsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows",
  component: () => (
    <ReadingPage>
      <PageHeader heading={false} name="Settings" />
      <WorkflowList />
    </ReadingPage>
  ),
});

export const settingsWorkflowRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "workflows/$workflowId",
  component: () => (
    <ReadingPage>
      <PageHeader heading={false} name="Settings" />
      <WorkflowPage workflowId={settingsWorkflowRoute.useParams().workflowId} />
    </ReadingPage>
  ),
});
