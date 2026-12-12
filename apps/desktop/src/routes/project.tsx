import { createRoute, Link, useParams } from "@tanstack/react-router";
import { useEffect } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import {
  forgetLastOpen,
  type ProjectView,
  storeLastOpen,
} from "@/features/shell/device-state";
import { ErrorState, Loading } from "@/features/shell/states";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

/** A project's view, until the list and board views replace it. */
function ProjectPage({ view }: { view: ProjectView }) {
  const { projectId } = useParams({ strict: false });
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const project = projects.data?.find((candidate) => candidate.id === projectId);
  const known = projects.isSuccess;

  useEffect(() => {
    if (!projectId || !known) return;
    if (project) storeLastOpen({ projectId, view });
    else forgetLastOpen(projectId);
  }, [projectId, known, project, view]);

  if (projects.isPending) return <Loading label="Loading project" />;
  if (projects.isError) {
    return (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The project could not be loaded"
      />
    );
  }
  if (!project) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Project not found</EmptyTitle>
          <EmptyDescription>This workspace has no such project.</EmptyDescription>
        </EmptyHeader>
        <Button render={<Link to="/" />} variant="outline">
          Back to start
        </Button>
      </Empty>
    );
  }
  return (
    <section>
      <h1 className="font-heading font-semibold text-xl">{project.title}</h1>
      <p className="text-muted-foreground text-sm">
        The {view} view of {project.key} is not available yet.
      </p>
    </section>
  );
}

export const projectListRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/list",
  component: () => <ProjectPage view="list" />,
});

export const projectBoardRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/board",
  component: () => <ProjectPage view="board" />,
});
