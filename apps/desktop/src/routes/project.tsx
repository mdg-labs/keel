import { createRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { ListView } from "@/features/list/list-view";
import { type ListSort, parseListSearch, sortOf } from "@/features/list/list-search";
import {
  forgetLastOpen,
  type ProjectView,
  storeLastOpen,
} from "@/features/shell/device-state";
import { ErrorState, Loading } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

/** A project's page: its title, and `children` for the project once it is known to exist. */
function ProjectPage({
  view,
  children,
}: {
  view: ProjectView;
  children: (project: Node_Serialize) => ReactNode;
}) {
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
    <section className="flex flex-col gap-4">
      <h1 className="font-heading font-semibold text-xl">{project.title}</h1>
      {children(project)}
    </section>
  );
}

/** The list of a project: the sort and the open item are in the URL (`ListSearch`). */
function ProjectList({ project }: { project: Node_Serialize }) {
  const search = projectListRoute.useSearch();
  const navigate = useNavigate({ from: projectListRoute.fullPath });
  return (
    <ListView
      onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
      onSortChange={(sort: ListSort) =>
        void navigate({
          search: (previous) => ({ ...previous, sort: sort.column, dir: sort.direction }),
          replace: true,
        })
      }
      projectId={project.id}
      sort={sortOf(search)}
    />
  );
}

export const projectListRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/list",
  validateSearch: parseListSearch,
  component: () => <ProjectPage view="list">{(project) => <ProjectList project={project} />}</ProjectPage>,
});

export const projectBoardRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/board",
  component: () => (
    <ProjectPage view="board">
      {(project) => (
        <p className="text-muted-foreground text-sm">
          The board view of {project.key} is not available yet.
        </p>
      )}
    </ProjectPage>
  ),
});
