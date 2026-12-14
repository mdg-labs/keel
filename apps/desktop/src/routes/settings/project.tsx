import { createRoute } from "@tanstack/react-router";
import { ProjectSettingsPage } from "@/features/settings/projects/project-settings-page";
import { ReadingColumn } from "@/features/settings/layout/settings-layout";
import { PageHeader } from "@/features/shell/header-bar";
import { rootRoute } from "../root";

/** The settings of a project, reached from the settings button in the project's header. */
export const projectSettingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/settings",
  component: () => (
    <ReadingColumn>
      <PageHeader heading={false} name="Project settings" />
      <ProjectSettingsPage projectId={projectSettingsRoute.useParams().projectId} />
    </ReadingColumn>
  ),
});
