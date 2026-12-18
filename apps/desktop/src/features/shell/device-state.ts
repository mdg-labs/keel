/**
 * Interface state that belongs to this device, not to the workspace (open question Q7): what the
 * shell remembers between runs in the webview's local storage. A value that is missing, unreadable
 * or of another shape reads as "nothing remembered".
 */

export const SIDEBAR_OPEN_KEY = "keel.sidebar-open";
export const LAST_OPEN_KEY = "keel.last-open";
export const DISMISSED_SYNC_WARNINGS_KEY = "keel.dismissed-sync-warnings";
export const RECENT_ITEMS_KEY = "keel.recent-items";
export const LAST_VIEWS_KEY = "keel.last-views";

export const PROJECT_VIEWS = ["list", "board", "calendar", "gantt"] as const;
export type ProjectView = (typeof PROJECT_VIEWS)[number];

export type LastOpen = { projectId: string; view: ProjectView };

export function isProjectView(value: unknown): value is ProjectView {
  return PROJECT_VIEWS.includes(value as ProjectView);
}

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Storage is blocked or full: the choice applies for this run and is not kept.
  }
}

/** Whether the sidebar was left open; open when nothing is remembered. */
export function readSidebarOpen(): boolean {
  return read(SIDEBAR_OPEN_KEY) !== "false";
}

export function storeSidebarOpen(open: boolean): void {
  write(SIDEBAR_OPEN_KEY, String(open));
}

/** The project and view that were open last. */
export function readLastOpen(): LastOpen | null {
  const stored = read(LAST_OPEN_KEY);
  if (stored === null) return null;
  try {
    const value: unknown = JSON.parse(stored);
    if (typeof value !== "object" || value === null) return null;
    const { projectId, view } = value as Record<string, unknown>;
    if (typeof projectId !== "string" || projectId === "" || !isProjectView(view)) return null;
    return { projectId, view };
  } catch {
    return null;
  }
}

export function storeLastOpen(last: LastOpen): void {
  write(LAST_OPEN_KEY, JSON.stringify(last));
}

/** Drops the remembered project when it is `projectId`, e.g. because it no longer exists. */
export function forgetLastOpen(projectId: string): void {
  if (readLastOpen()?.projectId !== projectId) return;
  try {
    window.localStorage.removeItem(LAST_OPEN_KEY);
  } catch {
    // Nothing to drop when storage is blocked.
  }
}

function readLastViews(): Record<string, string> {
  const stored = read(LAST_VIEWS_KEY);
  if (stored === null) return {};
  try {
    const value: unknown = JSON.parse(stored);
    if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
    const kept: Record<string, string> = {};
    for (const [projectId, viewId] of Object.entries(value)) {
      if (typeof viewId === "string" && viewId !== "") kept[projectId] = viewId;
    }
    return kept;
  } catch {
    return {};
  }
}

/** The saved view that was open last in the project, if one was and none was closed since. */
export function readLastView(projectId: string): string | null {
  return readLastViews()[projectId] ?? null;
}

/** Remembers that the saved view `viewId` is the one open in the project. */
export function storeLastView(projectId: string, viewId: string): void {
  const all = readLastViews();
  if (all[projectId] === viewId) return;
  all[projectId] = viewId;
  write(LAST_VIEWS_KEY, JSON.stringify(all));
}

/** Drops the project's remembered view; with `viewId`, only when it is that one. */
export function forgetLastView(projectId: string, viewId?: string): void {
  const all = readLastViews();
  if (!(projectId in all) || (viewId !== undefined && all[projectId] !== viewId)) return;
  delete all[projectId];
  write(LAST_VIEWS_KEY, JSON.stringify(all));
}

/** The synced folders whose warning was dismissed, by the folder's path. */
export function readDismissedSyncWarnings(): string[] {
  const stored = read(DISMISSED_SYNC_WARNINGS_KEY);
  if (stored === null) return [];
  try {
    const value: unknown = JSON.parse(stored);
    if (!Array.isArray(value)) return [];
    return value.filter((path): path is string => typeof path === "string");
  } catch {
    return [];
  }
}

/** Remembers that the warning about the synced folder `root` was dismissed. */
export function dismissSyncWarning(root: string): void {
  const dismissed = readDismissedSyncWarnings();
  if (dismissed.includes(root)) return;
  write(DISMISSED_SYNC_WARNINGS_KEY, JSON.stringify([...dismissed, root]));
}

/** The most items kept as recent per workspace. */
export const MAX_RECENT_ITEMS = 5;

/** An item that was opened from the command palette, as it was named then. */
export type RecentItem = { id: string; key: string; title: string; kind: "epic" | "task" | "subtask" };

function isRecentItem(value: unknown): value is RecentItem {
  if (typeof value !== "object" || value === null) return false;
  const { id, key, title, kind } = value as Record<string, unknown>;
  return (
    typeof id === "string" &&
    id !== "" &&
    typeof key === "string" &&
    typeof title === "string" &&
    (kind === "epic" || kind === "task" || kind === "subtask")
  );
}

function readRecentItemsByWorkspace(): Record<string, RecentItem[]> {
  const stored = read(RECENT_ITEMS_KEY);
  if (stored === null) return {};
  try {
    const value: unknown = JSON.parse(stored);
    if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
    const kept: Record<string, RecentItem[]> = {};
    for (const [workspaceId, items] of Object.entries(value)) {
      if (Array.isArray(items)) kept[workspaceId] = items.filter(isRecentItem).slice(0, MAX_RECENT_ITEMS);
    }
    return kept;
  } catch {
    return {};
  }
}

/** The items opened last from the palette in the workspace, the latest first. */
export function readRecentItems(workspaceId: string): RecentItem[] {
  return readRecentItemsByWorkspace()[workspaceId] ?? [];
}

/** Puts `item` first among the workspace's recent items; an earlier entry of the same item goes. */
export function storeRecentItem(workspaceId: string, item: RecentItem): void {
  const all = readRecentItemsByWorkspace();
  const others = (all[workspaceId] ?? []).filter((recent) => recent.id !== item.id);
  all[workspaceId] = [item, ...others].slice(0, MAX_RECENT_ITEMS);
  write(RECENT_ITEMS_KEY, JSON.stringify(all));
}
