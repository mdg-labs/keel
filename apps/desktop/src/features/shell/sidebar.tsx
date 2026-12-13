import { Link, useParams, useRouterState } from "@tanstack/react-router";
import {
  ActivityIcon,
  FolderIcon,
  SearchIcon,
  SettingsIcon,
  Trash2Icon,
  type LucideIcon,
} from "lucide-react";
import { AppVersion } from "@/components/app-version";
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
import { WorkspaceSwitcher } from "@/features/workspaces/switcher";
import { useCoreQuery } from "@/lib/use-core";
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
    <SidebarMenu>
      {projects.data.map((project) => {
        const active = project.id === activeProjectId;
        return (
          <SidebarMenuItem key={project.id}>
            <SidebarMenuButton
              aria-current={active ? "page" : undefined}
              isActive={active}
              render={<Link params={{ projectId: project.id }} to="/projects/$projectId/list" />}
            >
              <FolderIcon />
              <span>
                <span className="font-mono text-muted-foreground text-xs">{project.key}</span>{" "}
                {project.title}
              </span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        );
      })}
    </SidebarMenu>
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

/** The workspace switcher, the projects and the places outside a project, with the theme and version. */
export function AppSidebar({ workspaceName }: { workspaceName: string }) {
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
          <ThemeSwitch />
        </div>
      </SidebarFooter>
    </Sidebar>
  );
}
