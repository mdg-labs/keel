import { createRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import { SettingsIcon } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTab } from "@/components/ui/tabs";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Board } from "@/features/board/board";
import type { Condition } from "@/features/filters/ast";
import { FilterBar } from "@/features/filters/filter-bar";
import { GroupMenu } from "@/features/filters/group-menu";
import { SortMenu } from "@/features/filters/sort-menu";
import { conditionsOf, type GroupBy, toFilterParam } from "@/features/filters/url";
import {
  type ListSearch,
  type ListSort,
  parseListSearch,
  sortParams,
  sortsOf,
} from "@/features/list/list-search";
import { ListView } from "@/features/list/list-view";
import { DuplicatePrefixAlert } from "@/features/markers/duplicate-prefix-alert";
import {
  forgetLastOpen,
  isProjectView,
  type ProjectView,
  storeLastOpen,
} from "@/features/shell/device-state";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { ErrorState, Loading } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

/** The switch between the views of a project: each is a route, and the open item, the filter and the sort stay. */
function ViewSwitch({ projectId, view }: { projectId: string; view: ProjectView }) {
  const navigate = useNavigate();
  return (
    <Tabs
      onValueChange={(next) => {
        if (!isProjectView(next) || next === view) return;
        const search = (previous: ListSearch) => ({ ...previous });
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
      <PageHeader heading={false} name={project.title} />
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
      <DuplicatePrefixAlert project={project} />
      {children(project)}
    </section>
  );
}

/**
 * What the list and the board of a project share: the filter bar over them, with the conditions
 * kept in the URL (`ListSearch`) next to the open item.
 */
function useViewSearch(from: typeof projectListRoute.fullPath | typeof projectBoardRoute.fullPath) {
  const navigate = useNavigate({ from });
  return (patch: Partial<ListSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true });
}

/** The list of a project: the filter, the sort, the grouping and the open item are in the URL (`ListSearch`). */
function ProjectList({ project }: { project: Node_Serialize }) {
  const search = projectListRoute.useSearch();
  const navigate = useNavigate({ from: projectListRoute.fullPath });
  const update = useViewSearch(projectListRoute.fullPath);
  const conditions = conditionsOf(search.filter);
  const sorts = sortsOf(search);
  const group: GroupBy | null = search.group ?? null;
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  return (
    <div className="flex flex-col gap-3">
      <FilterBar conditions={conditions} onChange={setConditions} projectId={project.id}>
        <SortMenu onChange={(next: ListSort[]) => update(sortParams(next))} sorts={sorts} />
        <GroupMenu group={group} onChange={(next) => update({ group: next ?? undefined })} />
      </FilterBar>
      <ListView
        conditions={conditions}
        group={group}
        onClearFilters={() => setConditions([])}
        onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
        onSortsChange={(next) => update(sortParams(next))}
        projectId={project.id}
        sorts={sorts}
      />
    </div>
  );
}

export const projectListRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/list",
  validateSearch: parseListSearch,
  component: () => (
    <ReadingPage>
      <ProjectPage view="list">{(project) => <ProjectList project={project} />}</ProjectPage>
    </ReadingPage>
  ),
});

/** The board of a project: the filter and the open item are in the URL, as on the list. */
function ProjectBoard({ project }: { project: Node_Serialize }) {
  const search = projectBoardRoute.useSearch();
  const navigate = useNavigate({ from: projectBoardRoute.fullPath });
  const update = useViewSearch(projectBoardRoute.fullPath);
  const conditions = conditionsOf(search.filter);
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  return (
    <div className="flex flex-col gap-3">
      <FilterBar conditions={conditions} onChange={setConditions} projectId={project.id} />
      <Board
        conditions={conditions}
        onClearFilters={() => setConditions([])}
        onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
        projectId={project.id}
      />
    </div>
  );
}

export const projectBoardRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/board",
  validateSearch: parseListSearch,
  component: () => (
    <ReadingPage>
      <ProjectPage view="board">{(project) => <ProjectBoard project={project} />}</ProjectPage>
    </ReadingPage>
  ),
});
