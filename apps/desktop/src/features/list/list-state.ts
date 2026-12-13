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
