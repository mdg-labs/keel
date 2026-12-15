import { createRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import { PlusIcon, SettingsIcon } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { Count } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { Board } from "@/features/board/board";
import type { Condition } from "@/features/filters/ast";
import { ActiveFilters, FilterControl } from "@/features/filters/filter-bar";
import { GroupMenu } from "@/features/filters/group-menu";
import { SortMenu } from "@/features/filters/sort-menu";
import { conditionsOf, type GroupBy, toFilterParam } from "@/features/filters/url";
import { type ListSort, sortParams, sortsOf } from "@/features/list/list-search";
import { ListView } from "@/features/list/list-view";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { DuplicatePrefixAlert } from "@/features/markers/duplicate-prefix-alert";
import {
  forgetLastOpen,
  forgetLastView,
  type ProjectView,
  storeLastOpen,
} from "@/features/shell/device-state";
import { PageHeader } from "@/features/shell/header-bar";
import { ProjectSwitch } from "@/features/shell/project-switch";
import { ReadingPage } from "@/features/shell/reading-page";
import { ErrorState, Loading } from "@/features/shell/states";
import { Toolbar } from "@/features/shell/toolbar";
import { SaveViewButton } from "@/features/views/save-view";
import { OpenView } from "@/features/views/view-header";
import { parseViewSearch, stateOfSearch, type ViewSearch } from "@/features/views/view-state";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

/** The type of a toolbar control: UI size, and the 24 px items a 28 px segmented control is made of. */
const SWITCH_ITEM = "h-6 text-ui sm:h-6 sm:text-ui";

/**
 * The switch between the pages of a project: each is a route, and the open item, the filter and
 * the sort stay. A saved view is of one kind, so the other page leaves it.
 */
function ViewSwitch({ projectId, view }: { projectId: string; view: ProjectView }) {
  const search = (previous: ViewSearch) => ({ ...previous, view: undefined });
  return (
    <SegmentedControl aria-label="View" className="rounded-md" render={<nav />} size="sm">
      <SegmentedControlItem
        className={SWITCH_ITEM}
        render={
          <Link
            aria-current={view === "list" ? "page" : undefined}
            params={{ projectId }}
            search={search}
            to="/projects/$projectId/list"
          />
        }
      >
        List
      </SegmentedControlItem>
      <SegmentedControlItem
        className={SWITCH_ITEM}
        render={
          <Link
            aria-current={view === "board" ? "page" : undefined}
            params={{ projectId }}
            search={search}
            to="/projects/$projectId/board"
          />
        }
      >
        Board
      </SegmentedControlItem>
    </SegmentedControl>
  );
}

/**
 * A project's page: the header bar names it, the toolbar carries the view switch, the count, the
 * view's `controls` (filter, sort and group) and the actions, and `children` draws the view once
 * the project is known to exist. The view tells the toolbar how many items match through
 * `onTotal`, or never does, and then no count is shown (never a zero in its place). `search` is the
 * URL's state: "Save view" keeps it as a view, and the row under the toolbar shows the saved view
 * it names, if any; `onSearch` changes it.
 */
function ProjectPage({
  view,
  search,
  onSearch,
  controls,
  children,
}: {
  view: ProjectView;
  search: ViewSearch;
  onSearch: (patch: Partial<ViewSearch>) => void;
  controls: (project: Node_Serialize) => ReactNode;
  children: (project: Node_Serialize, onTotal: (total: number | null) => void) => ReactNode;
}) {
  const { projectId } = useParams({ strict: false });
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const project = projects.data?.find((candidate) => candidate.id === projectId);
  const known = projects.isSuccess;
  const readOnly = useReadOnly();
  const [creating, setCreating] = useState(false);
  const [total, setTotal] = useState<number | null>(null);
  const switcher = useMemo(
    () => (project ? <ProjectSwitch project={project} view={view} /> : null),
    [project, view],
  );

  useEffect(() => {
    if (!projectId || !known) return;
    if (project) storeLastOpen({ projectId, view });
    else forgetLastOpen(projectId);
  }, [projectId, known, project, view]);

  const openView = search.view;
  useEffect(() => {
    if (projectId && known && openView === undefined) forgetLastView(projectId);
  }, [projectId, known, openView]);

  if (projects.isPending) {
    return (
      <ReadingPage>
        <Loading label="Loading project" />
      </ReadingPage>
    );
  }
  if (projects.isError) {
    return (
      <ReadingPage>
        <ErrorState
          error={projects.error}
          onRetry={() => void projects.refetch()}
          title="The project could not be loaded"
        />
      </ReadingPage>
    );
  }
  if (!project) {
    return (
      <ReadingPage>
        <Empty>
          <EmptyHeader>
            <EmptyTitle>Project not found</EmptyTitle>
            <EmptyDescription>This workspace has no such project.</EmptyDescription>
          </EmptyHeader>
          <Button render={<Link to="/" />} variant="outline">
            Back to start
          </Button>
        </Empty>
      </ReadingPage>
    );
  }
  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <PageHeader control={switcher} name={project.title} />
      <div className="px-3 pt-3 empty:hidden">
        <DuplicatePrefixAlert project={project} />
      </div>
      <Toolbar
        aria-label="Project view"
        controls={controls(project)}
        end={
          <>
            <SaveViewButton
              kind={view}
              onSaved={(id) => {
                if (id) onSearch({ view: id });
              }}
              project={project}
              state={stateOfSearch(search)}
            />
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    aria-label="Project settings"
                    render={
                      <Link params={{ projectId: project.id }} to="/projects/$projectId/settings" />
                    }
                    size="icon-sm"
                    variant="ghost"
                  />
                }
              >
                <SettingsIcon className="size-3.5" />
              </TooltipTrigger>
              <TooltipPopup side="bottom">Project settings</TooltipPopup>
            </Tooltip>
            <Button
              className="text-ui sm:text-ui"
              disabled={readOnly}
              onClick={() => setCreating(true)}
              size="sm"
            >
              <PlusIcon className="size-3.5" />
              New item
            </Button>
          </>
        }
        start={
          <>
            <ViewSwitch projectId={project.id} view={view} />
            {total === null ? null : (
              <Count aria-live="polite" className="whitespace-nowrap">
                {total.toLocaleString()} {total === 1 ? "item" : "items"}
              </Count>
            )}
          </>
        }
      />
      {openView === undefined ? null : (
        <OpenView
          key={openView}
          kind={view}
          onSearch={onSearch}
          project={project}
          search={search}
          viewId={openView}
        />
      )}
      {children(project, setTotal)}
      <CreateItemDialog onOpenChange={setCreating} open={creating} projectId={project.id} />
    </section>
  );
}

/**
 * What the list and the board of a project share: the conditions kept in the URL (`ViewSearch`)
 * next to the open item and the open saved view, and the function that changes them.
 */
function useViewSearch(from: typeof projectListRoute.fullPath | typeof projectBoardRoute.fullPath) {
  const navigate = useNavigate({ from });
  return (patch: Partial<ViewSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true });
}

/** The state of the list that its toolbar controls and its view share: the filter, the sort and the grouping, from the URL. */
function useListState() {
  const search = projectListRoute.useSearch();
  const update = useViewSearch(projectListRoute.fullPath);
  const conditions = conditionsOf(search.filter);
  const sorts = sortsOf(search);
  const group: GroupBy | null = search.group ?? null;
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  return { search, update, conditions, sorts, group, setConditions };
}

type ListState = ReturnType<typeof useListState>;

/** The list of a project: the active conditions under the toolbar, then the list. */
function ProjectList({
  project,
  onTotal,
  state: { search, update, conditions, sorts, group, setConditions },
}: {
  project: Node_Serialize;
  onTotal: (total: number | null) => void;
  state: ListState;
}) {
  const navigate = useNavigate({ from: projectListRoute.fullPath });
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ActiveFilters conditions={conditions} onChange={setConditions} projectId={project.id} />
      <ListView
        conditions={conditions}
        group={group}
        onClearFilters={() => setConditions([])}
        onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
        openItem={search.item}
        onSortsChange={(next) => update(sortParams(next))}
        onTotal={onTotal}
        projectId={project.id}
        sorts={sorts}
      />
    </div>
  );
}

export const projectListRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/list",
  validateSearch: parseViewSearch,
  component: ProjectListPage,
});

function ProjectListPage() {
  const state = useListState();
  const { conditions, sorts, group, setConditions, update } = state;
  return (
    <ProjectPage
      controls={(project) => (
        <>
          <FilterControl conditions={conditions} onChange={setConditions} projectId={project.id} />
          <SortMenu
            onChange={(next: ListSort[]) => update(sortParams(next))}
            projectId={project.id}
            sorts={sorts}
          />
          <GroupMenu group={group} onChange={(next) => update({ group: next ?? undefined })} />
        </>
      )}
      onSearch={update}
      search={state.search}
      view="list"
    >
      {(project, onTotal) => <ProjectList onTotal={onTotal} project={project} state={state} />}
    </ProjectPage>
  );
}

/** The board of a project: the filter and the open item are in the URL, as on the list. */
function ProjectBoard({
  project,
  conditions,
  setConditions,
}: {
  project: Node_Serialize;
  conditions: Condition[];
  setConditions: (conditions: Condition[]) => void;
}) {
  const navigate = useNavigate({ from: projectBoardRoute.fullPath });
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ActiveFilters conditions={conditions} onChange={setConditions} projectId={project.id} />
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
  validateSearch: parseViewSearch,
  component: ProjectBoardPage,
});

function ProjectBoardPage() {
  const search = projectBoardRoute.useSearch();
  const update = useViewSearch(projectBoardRoute.fullPath);
  const conditions = conditionsOf(search.filter);
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  return (
    <ProjectPage
      controls={(project) => (
        <FilterControl conditions={conditions} onChange={setConditions} projectId={project.id} />
      )}
      onSearch={update}
      search={search}
      view="board"
    >
      {(project) => (
        <ProjectBoard conditions={conditions} project={project} setConditions={setConditions} />
      )}
    </ProjectPage>
  );
}
