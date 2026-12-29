import {
  ActivityIcon,
  ArchiveIcon,
  ArchiveRestoreIcon,
  BracesIcon,
  CalendarIcon,
  ColumnsIcon,
  FolderIcon,
  FolderPlusIcon,
  GanttChartIcon,
  ImportIcon,
  KeyboardIcon,
  ListIcon,
  PlusIcon,
  SearchIcon,
  SettingsIcon,
  SunMoonIcon,
  TableIcon,
  Trash2Icon,
} from "lucide-react";
import { useMemo } from "react";
import { type ExportTarget, WORKSPACE_EXPORT } from "@/features/projects/export";
import type { ProjectView } from "@/features/shell/device-state";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { shortcutOf } from "./keymap";
import { type Action, type ActionContext } from "./registry";
import { useRegisterActions } from "./registry-context";

/**
 * Opens `projectId` in `view`; `keepSearch` carries the filter, the sort, the grouping and the open
 * item of the page that is open, and leaves the saved view: a view is of one kind, so the other
 * page does not show it (the view switch of the toolbar does the same).
 */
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
      search: keepSearch ? (previous) => ({ ...previous, view: undefined }) : {},
    });
  } else if (view === "calendar") {
    void context.navigate({
      to: "/projects/$projectId/calendar",
      params,
      search: keepSearch ? (previous) => ({ ...previous, view: undefined }) : {},
    });
  } else if (view === "gantt") {
    void context.navigate({
      to: "/projects/$projectId/gantt",
      params,
      search: keepSearch ? (previous) => ({ ...previous, view: undefined }) : {},
    });
  } else {
    void context.navigate({
      to: "/projects/$projectId/list",
      params,
      search: keepSearch ? (previous) => ({ ...previous, view: undefined }) : {},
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

function exportAction(
  id: string,
  title: string,
  target: ExportTarget,
): Pick<Action, "id" | "title" | "group" | "icon" | "isBusy" | "run"> {
  return {
    id,
    title,
    group: "Workspace",
    icon: target.format === "csv" ? TableIcon : BracesIcon,
    isBusy: (context) => context.isExporting(target),
    run: (context) => context.exportToFile(target),
  };
}

/** Moves the focus to the search field of the page that is open, for a page that was already open. */
function focusSearchField() {
  document.querySelector<HTMLInputElement>("input[type=search]")?.focus();
}

const FIXED_ACTIONS: readonly Action[] = [
  {
    ...goTo("search", "Search", "/search", SearchIcon),
    shortcut: shortcutOf("go-to:search"),
    run: (context) => void context.navigate({ to: "/search" }).then(focusSearchField),
  },
  goTo("activity", "Activity", "/activity", ActivityIcon),
  goTo("trash", "Trash", "/trash", Trash2Icon),
  goTo("settings", "Settings", "/settings", SettingsIcon),
  {
    id: "new-item",
    title: "New item",
    group: "Create",
    keywords: ["create", "add", "epic", "task", "subtask"],
    shortcut: shortcutOf("new-item"),
    icon: PlusIcon,
    isAvailable: (context) => context.projectId !== undefined && !context.readOnly,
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
    isAvailable: (context) => !context.readOnly,
    run: (context) => context.openCreateProject(),
  },
  {
    id: "back-up-workspace",
    title: "Back up workspace…",
    group: "Workspace",
    keywords: ["backup", "copy", "file"],
    icon: ArchiveIcon,
    run: (context) => context.backUpWorkspace(),
  },
  {
    id: "restore-backup",
    title: "Restore from a backup…",
    group: "Workspace",
    keywords: ["workspace", "recover", "file"],
    icon: ArchiveRestoreIcon,
    run: (context) => context.restoreBackup(),
  },
  {
    ...exportAction("export-workspace-json", "Export workspace as JSON…", WORKSPACE_EXPORT),
    keywords: ["file", "download"],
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
    shortcut: shortcutOf("view:board"),
    icon: ColumnsIcon,
    isAvailable: (context) =>
      context.view !== null && context.view !== "board" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "board", true);
    },
  },
  {
    id: "view:calendar",
    title: "Switch to calendar",
    group: "View",
    keywords: ["dates", "month", "week", "schedule"],
    shortcut: shortcutOf("view:calendar"),
    icon: CalendarIcon,
    isAvailable: (context) =>
      context.view !== null && context.view !== "calendar" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "calendar", true);
    },
  },
  {
    id: "view:gantt",
    title: "Switch to Gantt",
    group: "View",
    keywords: ["timeline", "schedule", "dates", "chart"],
    shortcut: shortcutOf("view:gantt"),
    icon: GanttChartIcon,
    isAvailable: (context) =>
      context.view !== null && context.view !== "gantt" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "gantt", true);
    },
  },
  {
    id: "view:list",
    title: "Switch to list",
    group: "View",
    keywords: ["rows"],
    shortcut: shortcutOf("view:list"),
    icon: ListIcon,
    isAvailable: (context) =>
      context.view !== null && context.view !== "list" && context.projectId !== undefined,
    run: (context) => {
      if (context.projectId !== undefined) openView(context, context.projectId, "list", true);
    },
  },
  {
    id: "shortcuts",
    title: "Keyboard shortcuts",
    group: "Help",
    keywords: ["keys", "keyboard", "help", "hotkeys"],
    shortcut: shortcutOf("shortcuts"),
    icon: KeyboardIcon,
    run: (context) => context.openShortcuts(),
  },
];

/** The import into a project and its exports, offered while it is the open one. */
function projectFiles(project: Node_Serialize): Action[] {
  const isAvailable = (context: ActionContext) => context.projectId === project.id;
  return [
    {
      id: `import-csv:${project.id}`,
      title: "Import from CSV…",
      group: "Workspace",
      keywords: ["project", project.key, "tasks", "spreadsheet", "file", "upload"],
      icon: ImportIcon,
      isAvailable,
      disabledReason: (context) => context.readOnlyReason,
      run: (context) => context.importCsv(project),
    },
    {
      ...exportAction(`export-csv:${project.id}`, `Export ${project.title} as CSV…`, {
        format: "csv",
        project,
      }),
      keywords: ["project", project.key, "spreadsheet", "file", "download"],
      isAvailable,
    },
    {
      ...exportAction(`export-json:${project.id}`, `Export ${project.title} as JSON…`, {
        format: "json",
        project,
      }),
      keywords: ["project", project.key, "file", "download"],
      isAvailable,
    },
  ];
}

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
 * a project, backing up, restoring and exporting a workspace, importing into and exporting the
 * open project, the theme, the view of the open project and the list of shortcuts. The projects are listed from the
 * core, so the actions of a project exist for each live one.
 */
export function useBuiltinActions(): void {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const projectActions = useMemo(
    () =>
      (projects.data ?? []).flatMap((project) => [
        projectAction(project),
        ...projectFiles(project),
      ]),
    [projects.data],
  );
  useRegisterActions(FIXED_ACTIONS);
  useRegisterActions(projectActions);
}
