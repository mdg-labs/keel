import { Link, useNavigate, useParams, useRouterState } from "@tanstack/react-router";
import {
  ActivityIcon,
  FolderIcon,
  PlusIcon,
  SearchIcon,
  SettingsIcon,
  Trash2Icon,
  type LucideIcon,
} from "lucide-react";
import { useState } from "react";
import { AppVersion } from "@/components/app-version";
import { BrandPicker } from "@/components/brand-picker";
import { ThemeSwitch } from "@/components/theme-switch";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
} from "@/components/ui/sidebar";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { CreateProjectDialog } from "@/features/projects/create-project-dialog";
import { ProjectMenu } from "@/features/projects/project-menu";
import { WorkspaceSwitcher } from "@/features/workspaces/switcher";
import { useCoreQuery } from "@/lib/use-core";
import { forgetLastOpen } from "./device-state";
import { ErrorState } from "./states";

type Destination = {
  to: "/search" | "/activity" | "/trash" | "/settings";
  label: string;
  icon: LucideIcon;
};

const DESTINATIONS: Destination[] = [
  { to: "/search", label: "Search", icon: SearchIcon },
  { to: "/activity", label: "Activity", icon: ActivityIcon },
  { to: "/trash", label: "Trash", icon: Trash2Icon },
  { to: "/settings", label: "Settings", icon: SettingsIcon },
];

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
    return <p className="px-2 text-muted-foreground text-sm">No projects yet</p>;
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
                  <span className="font-mono text-muted-foreground text-xs">{project.key}</span>{" "}
                  {project.title}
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

function Destinations() {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  return (
    <SidebarMenu>
      {DESTINATIONS.map(({ to, label, icon: Icon }) => {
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

/** The workspace switcher, the projects (with "New project" and a context menu on each) and the places outside a project, with the theme and version. */
export function AppSidebar({ workspaceName }: { workspaceName: string }) {
  const [creating, setCreating] = useState(false);
  const navigate = useNavigate();
  return (
    <Sidebar>
      <SidebarHeader>
        <WorkspaceSwitcher workspaceName={workspaceName} />
      </SidebarHeader>
      <SidebarContent>
        <SidebarGroup>
          <SidebarGroupLabel>Projects</SidebarGroupLabel>
          <SidebarGroupContent>
            <Projects />
            <SidebarMenu>
              <SidebarMenuItem>
                <SidebarMenuButton onClick={() => setCreating(true)}>
                  <PlusIcon />
                  <span>New project</span>
                </SidebarMenuButton>
              </SidebarMenuItem>
            </SidebarMenu>
          </SidebarGroupContent>
        </SidebarGroup>
        <SidebarGroup>
          <SidebarGroupContent>
            <Destinations />
          </SidebarGroupContent>
        </SidebarGroup>
      </SidebarContent>
      <SidebarFooter>
        <div className="flex items-center justify-between gap-2 px-2">
          <AppVersion />
          <div className="flex items-center gap-1">
            <BrandPicker />
            <ThemeSwitch />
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
