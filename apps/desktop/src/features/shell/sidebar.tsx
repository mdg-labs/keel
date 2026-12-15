import { Link, useNavigate, useParams, useRouterState } from "@tanstack/react-router";
import {
  ActivityIcon,
  ChevronRightIcon,
  FolderIcon,
  PlusIcon,
  CommandIcon,
  SearchIcon,
  SettingsIcon,
  Trash2Icon,
  type LucideIcon,
} from "lucide-react";
import { useState } from "react";
import { AppVersion } from "@/components/app-version";
import { BrandPicker } from "@/components/brand-picker";
import { KeelMark } from "@/components/keel-mark";
import { ItemKey, ShortcutHint } from "@/components/marks";
import { ThemeSwitch } from "@/components/theme-switch";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupAction,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
} from "@/components/ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { CreateProjectDialog } from "@/features/projects/create-project-dialog";
import { ProjectMenu } from "@/features/projects/project-menu";
import { ViewsGroup } from "@/features/views/sidebar-views";
import { WorkspaceSwitcher } from "@/features/workspaces/switcher";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { forgetLastOpen } from "./device-state";
import { ErrorState } from "./states";

type Destination = {
  to: "/search" | "/activity" | "/trash" | "/settings";
  label: string;
  icon: LucideIcon;
};

const SEARCH: Destination = { to: "/search", label: "Search", icon: SearchIcon };
const ACTIVITY: Destination = { to: "/activity", label: "Activity", icon: ActivityIcon };
const TRASH: Destination = { to: "/trash", label: "Trash", icon: Trash2Icon };
const SETTINGS: Destination = { to: "/settings", label: "Settings", icon: SettingsIcon };

function Projects() {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const { projectId: activeProjectId } = useParams({ strict: false });
  const navigate = useNavigate();
  const duplicates = useDuplicateMarkers();

  if (projects.isPending) {
    return (
      <div aria-label="Loading projects" role="status">
        <SidebarMenuSkeleton showIcon />
        <SidebarMenuSkeleton showIcon />
        <SidebarMenuSkeleton showIcon />
      </div>
    );
  }
  if (projects.isError) {
    return (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The projects could not be loaded"
      />
    );
  }
  if (projects.data.length === 0) {
    return <p className="px-2 text-muted-foreground text-ui">No projects yet</p>;
  }
  return (
    <>
      <SidebarMenu>
        {projects.data.map((project) => {
          const active = project.id === activeProjectId;
          return (
            <ProjectMenu
              key={project.id}
              onDeleted={() => {
                // The page of a project that no longer exists would only say so: leave it, and do not
                // let the start page return to it.
                if (!active) return;
                forgetLastOpen(project.id);
                void navigate({ to: "/" });
              }}
              project={project}
            >
              <SidebarMenuButton
                aria-current={active ? "page" : undefined}
                isActive={active}
                render={<Link params={{ projectId: project.id }} to="/projects/$projectId/list" />}
              >
                <FolderIcon />
                <span>
                  <ItemKey>{project.key}</ItemKey> {project.title}
                  {duplicates.prefixes.has(project.id) ? (
                    <>
                      {" "}
                      <DuplicateBadge kind="prefix" />
                    </>
                  ) : null}
                </span>
              </SidebarMenuButton>
            </ProjectMenu>
          );
        })}
      </SidebarMenu>
      {duplicates.error ? (
        <div className="px-2">
          <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
        </div>
      ) : null}
    </>
  );
}

function Destinations({ items }: { items: Destination[] }) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  return (
    <SidebarMenu>
      {items.map(({ to, label, icon: Icon }) => {
        const active = pathname === to || pathname.startsWith(`${to}/`);
        return (
          <SidebarMenuItem key={to}>
            <SidebarMenuButton
              aria-current={active ? "page" : undefined}
              isActive={active}
              render={<Link to={to} />}
            >
              <Icon />
              <span>{label}</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        );
      })}
    </SidebarMenu>
  );
}

/** The projects as a collapsible group whose label carries the button that creates one. */
function ProjectsGroup({ onAdd }: { onAdd: () => void }) {
  const readOnly = useReadOnly();
  return (
    <Collapsible defaultOpen render={<SidebarGroup />}>
      <SidebarGroupLabel
        className="group/label [&>svg]:size-3.5"
        render={<CollapsibleTrigger />}
      >
        Projects
        <ChevronRightIcon className="group-data-[panel-open]/label:rotate-90" />
      </SidebarGroupLabel>
      <Tooltip>
        <TooltipTrigger
          render={
            <SidebarGroupAction aria-label="New project" disabled={readOnly} onClick={onAdd} />
          }
        >
          <PlusIcon />
        </TooltipTrigger>
        <TooltipPopup side="right">New project</TooltipPopup>
      </Tooltip>
      <CollapsiblePanel className="overflow-visible transition-none">
        <SidebarGroupContent>
          <Projects />
        </SidebarGroupContent>
      </CollapsiblePanel>
    </Collapsible>
  );
}

/**
 * The Keel mark and the workspace switcher, the button that opens the command palette, then Search
 * and Activity, the projects (a context menu
 * and a "…" menu on each), the saved views and the trash; at the foot Settings, the theme, the brand colour and the
 * version.
 */
export function AppSidebar({
  workspaceName,
  onOpenPalette,
}: {
  workspaceName: string;
  onOpenPalette: () => void;
}) {
  const [creating, setCreating] = useState(false);
  const navigate = useNavigate();
  return (
    <Sidebar>
      <SidebarHeader>
        <div className="flex items-center gap-1">
          <KeelMark className="ms-2" decorative size={20} />
          <div className="min-w-0 flex-1">
            <WorkspaceSwitcher workspaceName={workspaceName} />
          </div>
        </div>
        <Button
          className="w-full justify-start gap-2 text-ui text-muted-foreground sm:text-ui"
          onClick={onOpenPalette}
          size="sm"
          variant="outline"
        >
          <CommandIcon aria-hidden className="size-3.5" />
          Command palette
          <span className="ms-auto flex items-center gap-1">
            <ShortcutHint>Ctrl</ShortcutHint>
            <ShortcutHint>K</ShortcutHint>
          </span>
        </Button>
      </SidebarHeader>
      <SidebarContent className="gap-0">
        <SidebarGroup>
          <SidebarGroupContent>
            <Destinations items={[SEARCH, ACTIVITY]} />
          </SidebarGroupContent>
        </SidebarGroup>
        <ProjectsGroup onAdd={() => setCreating(true)} />
        <ViewsGroup />
        <SidebarGroup>
          <SidebarGroupContent>
            <Destinations items={[TRASH]} />
          </SidebarGroupContent>
        </SidebarGroup>
      </SidebarContent>
      <SidebarFooter>
        <Destinations items={[SETTINGS]} />
        <div className="flex items-center gap-1 px-2">
          <ThemeSwitch />
          <BrandPicker />
          <div className="ms-auto min-w-0 truncate">
            <AppVersion />
          </div>
        </div>
      </SidebarFooter>
      <CreateProjectDialog
        onCreated={(projectId) => {
          if (projectId === null) return;
          void navigate({ to: "/projects/$projectId/list", params: { projectId } });
        }}
        onOpenChange={setCreating}
        open={creating}
      />
    </Sidebar>
  );
}
