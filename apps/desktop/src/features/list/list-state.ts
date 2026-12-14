/**
 * Where a project's list was scrolled to, kept on this device (open question Q7) in the webview's
 * local storage. A value that is missing or unreadable reads as the top.
 */

const key = (projectId: string) => `keel.list-scroll.${projectId}`;

export function readScroll(projectId: string): number {
  try {
    const value = Number(window.localStorage.getItem(key(projectId)));
    return Number.isFinite(value) && value > 0 ? value : 0;
  } catch {
    return 0;
  }
}

export function storeScroll(projectId: string, top: number): void {
  try {
    window.localStorage.setItem(key(projectId), String(Math.round(top)));
  } catch {
    // Storage is blocked or full: the position is not kept.
  }
}

/**
 * The groups of a project's list that are collapsed, kept on this device in the webview's local
 * storage. Collapsing only hides rows: no query and no URL parameter depends on it. A value that
 * is missing or unreadable reads as nothing collapsed.
 */

const collapsedKey = (projectId: string) => `keel.list-collapsed.${projectId}`;

export function readCollapsed(projectId: string): ReadonlySet<string> {
  try {
    const value: unknown = JSON.parse(window.localStorage.getItem(collapsedKey(projectId)) ?? "[]");
    if (!Array.isArray(value)) return new Set();
    return new Set(value.filter((entry): entry is string => typeof entry === "string"));
  } catch {
    return new Set();
  }
}

export function storeCollapsed(projectId: string, collapsed: ReadonlySet<string>): void {
  try {
    window.localStorage.setItem(collapsedKey(projectId), JSON.stringify([...collapsed]));
  } catch {
    // Storage is blocked or full: the groups open again the next time.
  }
}
