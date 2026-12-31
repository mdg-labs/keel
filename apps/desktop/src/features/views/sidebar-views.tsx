import { Link, useParams, useRouterState } from "@tanstack/react-router";
import {
  ArrowDownIcon,
  ArrowUpIcon,
  BookmarkIcon,
  ChevronRightIcon,
  EllipsisIcon,
  PencilIcon,
  Trash2Icon,
} from "lucide-react";
import { useState } from "react";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuTrigger } from "@/components/ui/menu";
import {
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarMenu,
  SidebarMenuAction,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
} from "@/components/ui/sidebar";
import { toastManager } from "@/components/ui/toast";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { readLastOpen } from "@/features/shell/device-state";
import { ErrorState } from "@/features/shell/states";
import { announceDestructive } from "@/features/undo/announce";
import { NameDialog } from "@/features/workspaces/name-dialog";
import type { Node_Serialize, SavedView_Serialize } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { type ScopeViews, useScopedViews, useViewCommand } from "./use-views";
import { searchOfState, stateOfView } from "./view-state";

/**
 * The link a view opens: the list, the board, the calendar or the Gantt chart of `projectId`, with the view's state in the URL.
 * It is an element for the `render` of a menu button, which gives it its props, so it is not a component.
 */
function viewLink(view: SavedView_Serialize, projectId: string) {
  const search = { ...searchOfState(stateOfView(view).state, view.kind), view: view.id };
  if (view.kind === "board") {
    return <Link params={{ projectId }} search={search} to="/projects/$projectId/board" />;
  }
  if (view.kind === "calendar") {
    return <Link params={{ projectId }} search={search} to="/projects/$projectId/calendar" />;
  }
  if (view.kind === "gantt") {
    return <Link params={{ projectId }} search={search} to="/projects/$projectId/gantt" />;
  }
  return <Link params={{ projectId }} search={search} to="/projects/$projectId/list" />;
}

/** Says that a view command failed with `title`; an unknown outcome has been said by `execute`. */
function reportFailure(title: string, failure: unknown) {
  if (isOutcomeUnknown(failure)) return;
  toastManager.add({
    type: "error",
    title,
    description: failure instanceof Error ? failure.message : String(failure),
  });
}

/**
 * The "…" menu of a view: rename (a dialog), move up and down among the views of its scope, and
 * delete, which moves the view to the trash and offers to undo it from a toast. A read-only
 * workspace changes none of it.
 */
function ViewMenu({ view, siblings }: { view: SavedView_Serialize; siblings: SavedView_Serialize[] }) {
  const command = useViewCommand();
  const readOnly = useReadOnly();
  const [renaming, setRenaming] = useState(false);
  const at = siblings.findIndex((candidate) => candidate.id === view.id);

  async function run(title: string, next: Parameters<typeof command.run>[0]) {
    try {
      return await command.run(next);
    } catch (failure) {
      reportFailure(title, failure);
      return null;
    }
  }

  async function move(towards: "up" | "down") {
    const between =
      towards === "up"
        ? [siblings[at - 2]?.id ?? null, siblings[at - 1]?.id ?? null]
        : [siblings[at + 1]?.id ?? null, siblings[at + 2]?.id ?? null];
    await run(`${view.name} was not moved`, {
      type: "reorder_view",
      id: view.id,
      between: between as [string | null, string | null],
    });
  }

  async function remove() {
    const done = await run(`${view.name} was not deleted`, { type: "delete_view", id: view.id });
    if (done) announceDestructive(done, { title: `Deleted ${view.name}`, description: "It is in the trash." });
  }

  return (
    <>
      <Menu>
        <Tooltip>
          <TooltipTrigger
            render={
              <MenuTrigger
                render={<SidebarMenuAction aria-label={`Actions for ${view.name}`} showOnHover />}
              />
            }
          >
            <EllipsisIcon />
          </TooltipTrigger>
          <TooltipPopup side="right">View actions</TooltipPopup>
        </Tooltip>
        <MenuPopup align="start">
          <MenuItem disabled={readOnly} onClick={() => setRenaming(true)}>
            <PencilIcon />
            Rename…
          </MenuItem>
          <MenuItem disabled={readOnly || at <= 0} onClick={() => void move("up")}>
            <ArrowUpIcon />
            Move up
          </MenuItem>
          <MenuItem disabled={readOnly || at < 0 || at >= siblings.length - 1} onClick={() => void move("down")}>
            <ArrowDownIcon />
            Move down
          </MenuItem>
          <MenuSeparator />
          <MenuItem disabled={readOnly} onClick={() => void remove()} variant="destructive">
            <Trash2Icon />
            Delete view
          </MenuItem>
        </MenuPopup>
      </Menu>
      <NameDialog
        description="Only the name changes; the view keeps its filter, sort and grouping."
        initialName={view.name}
        onOpenChange={setRenaming}
        onSubmit={async (name) => {
          await command.run({ type: "rename_view", id: view.id, name });
          setRenaming(false);
        }}
        open={renaming}
        submitLabel="Rename"
        title="Rename view"
      />
    </>
  );
}

function ViewItem({
  view,
  siblings,
  projectId,
  active,
}: {
  view: SavedView_Serialize;
  siblings: SavedView_Serialize[];
  projectId: string | null;
  active: boolean;
}) {
  return (
    <SidebarMenuItem>
      <SidebarMenuButton
        aria-current={active ? "page" : undefined}
        disabled={projectId === null}
        isActive={active}
        render={projectId !== null ? viewLink(view, projectId) : undefined}
      >
        <BookmarkIcon />
        <span className="truncate">{view.name}</span>
      </SidebarMenuButton>
      <ViewMenu siblings={siblings} view={view} />
    </SidebarMenuItem>
  );
}

function ScopeSection({
  label,
  scope,
  openIn,
  activeView,
}: {
  label: string;
  scope: ScopeViews;
  openIn: string | null;
  activeView: string | undefined;
}) {
  const live = scope.views.filter((view) => view.tombstone === null);
  if (live.length === 0) return null;
  return (
    <section aria-label={`Views of ${label}`}>
      <p className="px-2 pt-1 pb-0.5 text-muted-foreground text-xs">{label}</p>
      <SidebarMenu>
        {live.map((view) => (
          <ViewItem
            active={view.id === activeView}
            key={view.id}
            projectId={view.scope.type === "project" ? view.scope.project : openIn}
            siblings={live}
            view={view}
          />
        ))}
      </SidebarMenu>
    </section>
  );
}

/**
 * Where a workspace view opens: the project that is open, else the one that was open last, else the
 * first. `null` when the workspace has no project.
 */
function workspaceTarget(projects: readonly Node_Serialize[], openProject: string | undefined) {
  const last = readLastOpen()?.projectId;
  const found =
    projects.find((project) => project.id === openProject) ??
    projects.find((project) => project.id === last) ??
    projects[0];
  return found?.id ?? null;
}

function Views() {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const views = useScopedViews(projects.data, false);
  const { projectId: openProject } = useParams({ strict: false });
  const activeView = useRouterState({
    select: (state) => (state.location.search as { view?: unknown }).view,
  });

  if (projects.data === undefined && projects.isError) {
    // The projects group above reports the failure and offers the retry; the views are
    // read once the projects are known, and are not said to be none.
    return (
      <p className="px-2 text-muted-foreground text-ui" role="status">
        The views are not available until the projects are loaded.
      </p>
    );
  }
  if (projects.data === undefined || views.status === "pending") {
    return (
      <div aria-label="Loading views" role="status">
        <SidebarMenuSkeleton showIcon />
        <SidebarMenuSkeleton showIcon />
      </div>
    );
  }
  if (views.status === "error") {
    return (
      <ErrorState error={views.error} onRetry={views.retry} title="The views could not be loaded" />
    );
  }
  const found = views.scopes.some((scope) => scope.views.some((view) => view.tombstone === null));
  if (!found) return <p className="px-2 text-muted-foreground text-ui">No saved views yet</p>;
  const openIn = workspaceTarget(projects.data, openProject);
  return (
    <>
      {views.scopes.map((scope) => {
        const owner = scope.scope;
        const project =
          owner.type === "project"
            ? projects.data.find((candidate) => candidate.id === owner.project)
            : undefined;
        return (
          <ScopeSection
            activeView={typeof activeView === "string" ? activeView : undefined}
            key={project?.id ?? "workspace"}
            label={project ? project.title : "Workspace"}
            openIn={openIn}
            scope={scope}
          />
        );
      })}
    </>
  );
}

/**
 * The saved views as a collapsible group of the sidebar: those of the workspace, then those of each
 * project, in the order the core keeps them. While they load the group shows rows, when there are
 * none it says so, and when reading them failed it says that, with a retry.
 */
export function ViewsGroup() {
  return (
    <Collapsible defaultOpen render={<SidebarGroup />}>
      <SidebarGroupLabel className="group/label [&>svg]:size-3.5" render={<CollapsibleTrigger />}>
        Views
        <ChevronRightIcon className="group-data-[panel-open]/label:rotate-90" />
      </SidebarGroupLabel>
      <CollapsiblePanel className="overflow-visible transition-none">
        <SidebarGroupContent>
          <Views />
        </SidebarGroupContent>
      </CollapsiblePanel>
    </Collapsible>
  );
}
