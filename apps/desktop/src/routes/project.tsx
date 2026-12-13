import { createRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import { SettingsIcon } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTab } from "@/components/ui/tabs";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Board } from "@/features/board/board";
import { ListView } from "@/features/list/list-view";
import { type ListSort, parseListSearch, sortOf } from "@/features/list/list-search";
import {
  forgetLastOpen,
  isProjectView,
  type ProjectView,
  storeLastOpen,
} from "@/features/shell/device-state";
import { ErrorState, Loading } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

/** The switch between the views of a project: each is a route, and the open item stays open. */
function ViewSwitch({ projectId, view }: { projectId: string; view: ProjectView }) {
  const navigate = useNavigate();
  return (
    <Tabs
      onValueChange={(next) => {
        if (!isProjectView(next) || next === view) return;
        const search = (previous: { item?: string | undefined }) => ({ item: previous.item });
        void navigate(
          next === "board"
            ? { to: "/projects/$projectId/board", params: { projectId }, search }
            : { to: "/projects/$projectId/list", params: { projectId }, search },
        );
      }}
      value={view}
    >
      <TabsList>
        <TabsTab value="list">List</TabsTab>
        <TabsTab value="board">Board</TabsTab>
      </TabsList>
    </Tabs>
  );
}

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
      <div className="flex items-center justify-between gap-3">
        <h1 className="font-heading font-semibold text-xl">{project.title}</h1>
        <div className="flex items-center gap-2">
          <ViewSwitch projectId={project.id} view={view} />
          <Button
            aria-label="Project settings"
            render={<Link params={{ projectId: project.id }} to="/projects/$projectId/settings" />}
            size="icon-sm"
            variant="ghost"
          >
            <SettingsIcon />
          </Button>
        </div>
      </div>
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

/** The board of a project: the open item is in the URL, as on the list. */
function ProjectBoard({ project }: { project: Node_Serialize }) {
  const navigate = useNavigate({ from: projectBoardRoute.fullPath });
  return (
    <Board
      onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
      projectId={project.id}
    />
  );
}

export const projectBoardRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/board",
  component: () => <ProjectPage view="board">{(project) => <ProjectBoard project={project} />}</ProjectPage>,
});
