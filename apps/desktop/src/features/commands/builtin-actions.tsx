import {
  ActivityIcon,
  ColumnsIcon,
  FolderIcon,
  FolderPlusIcon,
  ListIcon,
  PlusIcon,
  SearchIcon,
  SettingsIcon,
  SunMoonIcon,
  Trash2Icon,
} from "lucide-react";
import { useMemo } from "react";
import type { ProjectView } from "@/features/shell/device-state";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { type Action, type ActionContext } from "./registry";
import { useRegisterActions } from "./registry-context";

/** Opens `projectId` in `view`; `keepSearch` carries the filter and the sort of the page that is open. */
function openView(
  context: ActionContext,
  projectId: string,
  view: ProjectView,
  keepSearch: boolean,
) {
  const params = { projectId };
  if (view === "board") {
    void context.navigate({
      to: "/projects/$projectId/board",
      params,
      search: keepSearch ? (previous) => ({ ...previous }) : {},
    });
  } else {
    void context.navigate({
      to: "/projects/$projectId/list",
      params,
      search: keepSearch ? (previous) => ({ ...previous }) : {},
    });
  }
}

function goTo(
  id: string,
  title: string,
  to: "/search" | "/activity" | "/trash" | "/settings",
  icon: Action["icon"],
): Action {
  return {
    id: `go-to:${id}`,
    title: `Go to ${title}`,
    group: "Go to",
    keywords: [title],
    icon,
    run: (context) => void context.navigate({ to }),
  };
}

const FIXED_ACTIONS: readonly Action[] = [
  goTo("search", "Search", "/search", SearchIcon),
  goTo("activity", "Activity", "/activity", ActivityIcon),
  goTo("trash", "Trash", "/trash", Trash2Icon),
  goTo("settings", "Settings", "/settings", SettingsIcon),
  {
    id: "new-item",
    title: "New item",
    group: "Create",
    keywords: ["create", "add", "epic", "task", "subtask"],
    icon: PlusIcon,
    isAvailable: (context) => context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) context.openCreateItem(context.projectId);
    },
  },
  {
    id: "new-project",
    title: "New project",
    group: "Create",
    keywords: ["create", "add"],
    icon: FolderPlusIcon,
    run: (context) => context.openCreateProject(),
  },
  {
    id: "toggle-theme",
    title: "Toggle theme",
    group: "Appearance",
    keywords: ["dark", "light", "mode"],
    icon: SunMoonIcon,
    run: (context) => context.toggleTheme(),
  },
  {
    id: "view:board",
    title: "Switch to board",
    group: "View",
    keywords: ["kanban", "columns"],
    icon: ColumnsIcon,
    isAvailable: (context) => context.view === "list" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "board", true);
    },
  },
  {
    id: "view:list",
    title: "Switch to list",
    group: "View",
    keywords: ["rows"],
    icon: ListIcon,
    isAvailable: (context) => context.view === "board" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "list", true);
    },
  },
];

function projectAction(project: Node_Serialize): Action {
  return {
    id: `go-to-project:${project.id}`,
    title: `Go to ${project.title}`,
    group: "Projects",
    keywords: ["project", project.key],
    icon: FolderIcon,
    run: (context) => openView(context, project.id, context.view ?? "list", false),
  };
}

/**
 * Registers the actions the app has of its own: going to a page or a project, creating an item or
 * a project, the theme and the view of the open project. The projects are listed from the core, so
 * an action exists for each live project.
 */
export function useBuiltinActions(): void {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const projectActions = useMemo(() => (projects.data ?? []).map(projectAction), [projects.data]);
  useRegisterActions(FIXED_ACTIONS);
  useRegisterActions(projectActions);
}
