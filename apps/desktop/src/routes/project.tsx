import { createRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import { PlusIcon, SettingsIcon } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { Count } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { Board, SkeletonLanes } from "@/features/board/board";
import { Calendar } from "@/features/calendar/calendar";
import { CALENDAR_RESERVE } from "@/features/calendar/use-calendar-items";
import {
  type CalendarSearch,
  calendarState,
  parseCalendarSearch,
  searchOfCalendar,
} from "@/features/calendar/calendar-search";
import { type Condition, localToday } from "@/features/filters/ast";
import { GanttControls } from "@/features/gantt/gantt-controls";
import {
  type GanttScale,
  type GanttSearch,
  parseGanttSearch,
  scaleOf,
  searchOfScale,
} from "@/features/gantt/gantt-search";
import { GanttSkeleton } from "@/features/gantt/gantt-skeleton";
import { LazyGanttView } from "@/features/gantt/lazy-gantt";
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
import { Delayed, ErrorState } from "@/features/shell/states";
import { Toolbar } from "@/features/shell/toolbar";
import { SaveViewButton } from "@/features/views/save-view";
import { OpenView } from "@/features/views/view-header";
import { parseViewSearch, stateOfSearch, type ViewSearch } from "@/features/views/view-state";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { cn } from "@/lib/utils";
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
      <SegmentedControlItem
        className={SWITCH_ITEM}
        render={
          <Link
            aria-current={view === "calendar" ? "page" : undefined}
            params={{ projectId }}
            search={search}
            to="/projects/$projectId/calendar"
          />
        }
      >
        Calendar
      </SegmentedControlItem>
      <SegmentedControlItem
        className={SWITCH_ITEM}
        render={
          <Link
            aria-current={view === "gantt" ? "page" : undefined}
            params={{ projectId }}
            search={search}
            to="/projects/$projectId/gantt"
          />
        }
      >
        Gantt
      </SegmentedControlItem>
    </SegmentedControl>
  );
}

const SKELETON_TITLES = ["w-2/5", "w-3/5", "w-1/3", "w-1/2"];

/**
 * What stands in for a project's page while the projects are read: the toolbar's line and, under
 * it, the rows of a list, the lanes of a board, the days of a calendar or the rows and bars of a Gantt chart, drawn after 200 ms (docs/design.md section 6.9).
 */
function LoadingProject({ view }: { view: ProjectView }) {
  return (
    <Delayed>
      <div aria-label="Loading project" className="flex min-h-0 flex-1 flex-col" role="status">
        <div aria-hidden className="flex h-10 shrink-0 items-center gap-3 border-b px-3">
          <Skeleton className="h-6 w-36" />
          <Skeleton className="h-3 w-14" />
        </div>
        {view === "board" ? (
          <SkeletonLanes />
        ) : view === "gantt" ? (
          <GanttSkeleton />
        ) : view === "calendar" ? (
          <>
            <div aria-hidden className="flex h-10 shrink-0 items-center gap-2 border-b px-3">
              <Skeleton className="h-7 w-28" />
              <Skeleton className="h-6 w-14" />
              <Skeleton className="h-4 w-28" />
            </div>
            <div aria-hidden className="grid min-h-0 flex-1 grid-cols-7 grid-rows-5">
              {Array.from({ length: 35 }, (_, cell) => (
                <div className="border-e border-b p-1.5" key={cell}>
                  <Skeleton className="h-3 w-4" />
                </div>
              ))}
            </div>
          </>
        ) : (
          <div aria-hidden className="flex flex-col">
            {Array.from({ length: 8 }, (_, row) => (
              <div className="flex h-8 items-center gap-2 border-b px-3" key={row}>
                <Skeleton className="size-3.5 shrink-0" />
                <Skeleton className="h-3 w-14 shrink-0" />
                <Skeleton className="size-3.5 shrink-0" />
                <Skeleton className={cn("h-3.5", SKELETON_TITLES[row % SKELETON_TITLES.length])} />
              </div>
            ))}
          </div>
        )}
      </div>
    </Delayed>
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
    return <LoadingProject view={view} />;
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
              state={stateOfSearch(search, view)}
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

/** The calendar of a project: the filter, the shown day and layout and the open item are in the URL, as on the board. */
function ProjectCalendar({
  project,
  search,
  conditions,
  setConditions,
  onTotal,
  onSearch,
  onOpenItem,
}: {
  project: Node_Serialize;
  search: CalendarSearch;
  conditions: Condition[];
  setConditions: (conditions: Condition[]) => void;
  onTotal: (total: number | null) => void;
  onSearch: (patch: Partial<CalendarSearch>) => void;
  onOpenItem: (id: string) => void;
}) {
  const { layout, date } = calendarState(search, localToday());
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ActiveFilters
        conditions={conditions}
        extras={CALENDAR_RESERVE}
        onChange={setConditions}
        projectId={project.id}
      />
      <Calendar
        conditions={conditions}
        date={date}
        layout={layout}
        onAnchor={(next) => onSearch(searchOfCalendar(layout, next))}
        onClearFilters={() => setConditions([])}
        onLayout={(next) => onSearch(searchOfCalendar(next, search.date ?? null))}
        onOpenItem={onOpenItem}
        onTotal={onTotal}
        openItem={search.item}
        projectId={project.id}
      />
    </div>
  );
}

export const projectCalendarRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/calendar",
  validateSearch: parseCalendarSearch,
  component: ProjectCalendarPage,
});

function ProjectCalendarPage() {
  const search = projectCalendarRoute.useSearch();
  const navigate = useNavigate({ from: projectCalendarRoute.fullPath });
  const update = (patch: Partial<CalendarSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true });
  const conditions = conditionsOf(search.filter);
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  return (
    <ProjectPage
      controls={(project) => (
        <FilterControl
          conditions={conditions}
          extras={CALENDAR_RESERVE}
          onChange={setConditions}
          projectId={project.id}
        />
      )}
      onSearch={update}
      search={search}
      view="calendar"
    >
      {(project, onTotal) => (
        <ProjectCalendar
          conditions={conditions}
          onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
          onSearch={update}
          onTotal={onTotal}
          project={project}
          search={search}
          setConditions={setConditions}
        />
      )}
    </ProjectPage>
  );
}

/** The Gantt chart of a project: the filter, the scale and the open item are in the URL, as on the board. */
function ProjectGantt({
  project,
  scale,
  conditions,
  setConditions,
  onTotal,
  onOpenItem,
  openItem,
  todayRequest,
  onChart,
}: {
  project: Node_Serialize;
  scale: GanttScale;
  conditions: Condition[];
  setConditions: (conditions: Condition[]) => void;
  onTotal: (total: number | null) => void;
  onOpenItem: (id: string) => void;
  openItem: string | undefined;
  todayRequest: number;
  onChart: (charted: boolean) => void;
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ActiveFilters conditions={conditions} onChange={setConditions} projectId={project.id} />
      <LazyGanttView
        conditions={conditions}
        onChart={onChart}
        onClearFilters={() => setConditions([])}
        onOpenItem={onOpenItem}
        onTotal={onTotal}
        openItem={openItem}
        projectId={project.id}
        scale={scale}
        todayRequest={todayRequest}
      />
    </div>
  );
}

export const projectGanttRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/gantt",
  validateSearch: parseGanttSearch,
  component: ProjectGanttPage,
});

function ProjectGanttPage() {
  const search = projectGanttRoute.useSearch();
  const navigate = useNavigate({ from: projectGanttRoute.fullPath });
  const update = (patch: Partial<GanttSearch>) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true });
  const conditions = conditionsOf(search.filter);
  const setConditions = (next: Condition[]) => update({ filter: toFilterParam(next) });
  const scale = scaleOf(search);
  const [todayRequest, setTodayRequest] = useState(0);
  const [charted, setCharted] = useState(false);
  return (
    <ProjectPage
      controls={(project) => (
        <>
          <GanttControls
            charted={charted}
            onScale={(next) => update(searchOfScale(next))}
            onToday={() => setTodayRequest((count) => count + 1)}
            scale={scale}
          />
          <FilterControl conditions={conditions} onChange={setConditions} projectId={project.id} />
        </>
      )}
      onSearch={update}
      search={search}
      view="gantt"
    >
      {(project, onTotal) => (
        <ProjectGantt
          conditions={conditions}
          onChart={setCharted}
          onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
          onTotal={onTotal}
          openItem={search.item}
          project={project}
          scale={scale}
          setConditions={setConditions}
          todayRequest={todayRequest}
        />
      )}
    </ProjectPage>
  );
}
