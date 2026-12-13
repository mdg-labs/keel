/**
 * Interface state that belongs to this device, not to the workspace (open question Q7): what the
 * shell remembers between runs in the webview's local storage. A value that is missing, unreadable
 * or of another shape reads as "nothing remembered".
 */

export const SIDEBAR_OPEN_KEY = "keel.sidebar-open";
export const LAST_OPEN_KEY = "keel.last-open";
export const DISMISSED_SYNC_WARNINGS_KEY = "keel.dismissed-sync-warnings";

export const PROJECT_VIEWS = ["list", "board"] as const;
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
