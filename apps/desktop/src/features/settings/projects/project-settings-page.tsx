import { Link } from "@tanstack/react-router";
import { FolderIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { RowsSkeleton } from "@/features/settings/settings-parts";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { PageHeader } from "@/features/shell/header-bar";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { NodeId } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { ProjectFields } from "./project-fields";
import { ProjectWorkflow } from "./project-workflow";

/**
 * The settings of one project, one section for each group of them. It names itself in the header
 * bar: the project, linked to its list, then "Settings".
 */
export function ProjectSettingsPage({ projectId }: { projectId: NodeId }) {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  if (projects.isPending) {
    return (
      <>
        <PageHeader name="Settings" />
        <Delayed>
          <RowsSkeleton label="Loading the project" rows={2} />
        </Delayed>
      </>
    );
  }
  if (projects.error) {
    return (
      <>
        <PageHeader name="Settings" />
        <ErrorState
          error={projects.error}
          onRetry={() => void projects.refetch()}
          title="The project could not be loaded"
        />
      </>
    );
  }
  const project = projects.data.find((candidate) => candidate.id === projectId);
  if (!project) {
    return (
      <>
        <PageHeader name="Settings" />
        <EmptyState
          action={
            <Button render={<Link to="/" />} size="sm" variant="outline">
              Back to start
            </Button>
          }
          description="This workspace has no such project."
          icon={FolderIcon}
          title="Project not found"
        />
      </>
    );
  }

  // The parent link takes `projectId` from the params of the current location, which is this page.
  return (
    <>
      <PageHeader name="Settings" parent={{ name: project.title, to: "/projects/$projectId/list" }} />
      <SettingsPage
        description={`The workflow and the custom fields of the items in ${project.title}.`}
        title="Project settings"
      >
        <ProjectWorkflow project={project} />
        <ProjectFields project={project} />
      </SettingsPage>
    </>
  );
}
