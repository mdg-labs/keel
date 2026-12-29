// Exporting a project, or the workspace, to a file: the save dialog, the command and what is told
// of its answer. The state is one for the whole app, since the project menu, Settings and the
// command palette start exports, an export outlives the page it was started on, and only one of
// the same thing in the same format runs at a time.
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useSyncExternalStore } from "react";
import { toastManager } from "@/components/ui/toast";
import { datedFileName } from "@/features/workspaces/backup";
import { folderName } from "@/features/workspaces/use-workspaces";
import { commands, type Node_Serialize, type WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { CoreError, settle } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";

type ExportedProject = Pick<Node_Serialize, "id" | "title">;

/** What is exported and as what; `project: null` is the whole workspace. Deleted things are never in it. */
export type ExportTarget =
  | { format: "json"; project: ExportedProject | null }
  | { format: "csv"; project: ExportedProject };

export const WORKSPACE_EXPORT: ExportTarget = { format: "json", project: null };

/** How long the toast of an export stays, longer than one that only confirms: it has an action. */
const ACTION_TIMEOUT = 15_000;

type ExportState = {
  /** The exports under way, from the save dialog to the shell's answer. */
  running: ReadonlySet<string>;
  /** Why the last export of a target failed. */
  failures: ReadonlyMap<string, string>;
};

const INITIAL: ExportState = { running: new Set(), failures: new Map() };

let state = INITIAL;
const listeners = new Set<() => void>();

function set(next: Partial<ExportState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const keyOf = (target: ExportTarget, workspace: string | undefined) =>
  `${target.format}:${target.project?.id ?? `workspace:${workspace}`}`;

function openWorkspaceOf(client: QueryClient) {
  return client.getQueryData<WorkspaceInfo_Serialize>(WORKSPACE_INFO_KEY)?.workspace;
}

/** Whether an export of a target is under way. */
export function useIsExporting(): (target: ExportTarget) => boolean {
  const workspace = openWorkspaceOf(useQueryClient())?.id;
  const running = useSyncExternalStore(subscribe, () => state.running);
  return (target) => running.has(keyOf(target, workspace));
}

/** Why the last export of `target` failed, or `null`. */
export function useExportFailure(target: ExportTarget): string | null {
  const workspace = openWorkspaceOf(useQueryClient())?.id;
  const failures = useSyncExternalStore(subscribe, () => state.failures);
  return failures.get(keyOf(target, workspace)) ?? null;
}

const reasonOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

async function showInFolder(path: string) {
  try {
    await revealItemInDir(path);
  } catch (error) {
    toastManager.add({
      type: "error",
      title: "The folder could not be opened",
      description: reasonOf(error),
    });
  }
}

function announce(target: ExportTarget, path: string) {
  toastManager.add({
    type: "success",
    title: target.project ? "Project exported" : "Workspace exported",
    description: folderName(path),
    timeout: ACTION_TIMEOUT,
    actionProps: { children: "Show in folder", onClick: () => void showInFolder(path) },
  });
}

/**
 * Asks where to and exports `target` there. Nothing happens when no workspace is open, while the
 * same export is under way, or when the save dialog is closed without a file. A file that is there
 * is replaced, which the save dialog has asked about. The export is of the workspace that was open
 * when it was asked for: when the app has switched to another one by the time the shell runs it,
 * the shell writes nothing and no failure is shown.
 */
export async function exportToFile(client: QueryClient, target: ExportTarget): Promise<void> {
  const workspace = openWorkspaceOf(client);
  if (!workspace) return;
  const key = keyOf(target, workspace.id);
  if (state.running.has(key)) return;
  const failures = new Map(state.failures);
  failures.delete(key);
  set({ running: new Set(state.running).add(key), failures });
  const what = target.project ? "project" : "workspace";
  const type = target.format.toUpperCase();
  let waiting: string | undefined;
  try {
    const path = await save({
      title: `Export the ${what} as ${type}`,
      defaultPath: datedFileName(
        target.project?.title ?? workspace.name,
        `Keel ${what}`,
        new Date(),
        target.format,
      ),
      filters: [{ name: type, extensions: [target.format] }],
    });
    if (path === null) return;
    waiting = toastManager.add({
      type: "loading",
      title: `Exporting the ${what}…`,
      description: folderName(path),
      timeout: 0,
    });
    await settle(
      target.format === "csv"
        ? commands.exportCsv(workspace.id, path, target.project.id)
        : commands.exportJson(workspace.id, path, target.project?.id ?? null),
    );
    announce(target, path);
  } catch (error) {
    // A refusal for a workspace that was left says nothing about the one that is open now.
    if (error instanceof CoreError && error.workspaceLeft) return;
    const reason = reasonOf(error);
    set({ failures: new Map(state.failures).set(key, reason) });
    toastManager.add({ type: "error", title: "The export failed", description: reason });
  } finally {
    if (waiting !== undefined) toastManager.close(waiting);
    const running = new Set(state.running);
    running.delete(key);
    set({ running });
  }
}

/** Forgets every export, for tests. */
export function resetExports(): void {
  set(INITIAL);
}
