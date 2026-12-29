// Backing the open workspace up to a file: the save dialog, the command and what is told of its
// answer. The state is one for the whole app, since Settings and the command palette both start a
// backup and only one runs at a time.
import type { QueryClient } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { toastManager } from "@/components/ui/toast";
import {
  commands,
  type WorkspaceBackup,
  type WorkspaceId,
  type WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import { CoreError, settle } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { folderName } from "./use-workspaces";

/** What the save and open dialogs offer. */
export const BACKUP_FILTERS = [{ name: "Keel backup", extensions: ["keelbackup"] }];

/** How long a warning about a backup stays, longer than a toast that only confirms. */
const WARNING_TIMEOUT = 15_000;

export type BackupState = {
  /** A backup is under way, from the save dialog to the core's answer. */
  running: boolean;
  /** Why the last backup failed, and which workspace it was of. */
  failure: { workspace: WorkspaceId; reason: string } | null;
};

const INITIAL: BackupState = { running: false, failure: null };

let state = INITIAL;
const listeners = new Set<() => void>();

function set(next: Partial<BackupState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useBackup(): BackupState {
  return useSyncExternalStore(subscribe, () => state);
}

/** A name for a save dialog to propose: `name`, without what a file name cannot hold, and the day. */
export function datedFileName(name: string, fallback: string, on: Date, extension: string): string {
  const clean = name.replace(/[<>:"/\\|?*\p{Cc}]/gu, "-").trim();
  const stem = Array.from(clean).slice(0, 80).join("").trim() || fallback;
  const day = [
    on.getFullYear(),
    String(on.getMonth() + 1).padStart(2, "0"),
    String(on.getDate()).padStart(2, "0"),
  ].join("-");
  return `${stem} ${day}.${extension}`;
}

/** The name the save dialog proposes for a backup: the workspace's name and the day. */
export function backupFileName(workspace: string, on: Date): string {
  return datedFileName(workspace, "Keel workspace", on, "keelbackup");
}

export function formatSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = bytes / 1000;
  let unit = 0;
  while (size >= 999.95 && unit < units.length - 1) {
    size /= 1000;
    unit += 1;
  }
  return `${size.toFixed(1)} ${units[unit]}`;
}

function warn(title: string, description: string) {
  toastManager.add({ type: "warning", title, description, timeout: WARNING_TIMEOUT });
}

/** The newest toast lies in front, so what is wrong with a backup comes after that it was written. */
function announce(backup: WorkspaceBackup) {
  toastManager.add({
    type: "success",
    title: "Workspace backed up",
    description: `${formatSize(Number(backup.size))} · ${folderName(backup.path)}`,
  });
  if (backup.restores_read_only) {
    warn("This backup restores read-only", "A newer version of Keel wrote this workspace.");
  }
  if (backup.mismatched_attachments > 0) {
    warn(
      "A damaged attachment is in the backup",
      backup.mismatched_attachments === 1
        ? "1 file does not have the content its name says."
        : `${backup.mismatched_attachments} files do not have the content their names say.`,
    );
  }
  if (backup.unread_changes > 0) {
    warn("The backup may lack some changes", "Some changes of another program could not be read.");
  }
}

/**
 * Asks where to and backs the open workspace up there. Nothing happens when no workspace is open,
 * while a backup is under way, or when the save dialog is closed without a file. The backup is of
 * the workspace that was open when it was asked for: when the app has switched to another one by
 * the time the shell runs it, the shell writes nothing and no failure is shown.
 */
export async function backUpWorkspace(client: QueryClient): Promise<void> {
  const workspace = client.getQueryData<WorkspaceInfo_Serialize>(WORKSPACE_INFO_KEY)?.workspace;
  if (state.running || !workspace) return;
  set({ running: true, failure: null });
  let waiting: string | undefined;
  try {
    const path = await save({
      title: "Back up the workspace",
      defaultPath: backupFileName(workspace.name, new Date()),
      filters: BACKUP_FILTERS,
    });
    if (path === null) return;
    waiting = toastManager.add({
      type: "loading",
      title: "Backing up the workspace…",
      timeout: 0,
    });
    announce(await settle(commands.workspaceBackup(workspace.id, path)));
  } catch (error) {
    // A refusal for a workspace that was left says nothing about the one that is open now.
    if (error instanceof CoreError && error.workspaceLeft) return;
    const reason = error instanceof Error ? error.message : String(error);
    set({ failure: { workspace: workspace.id, reason } });
    toastManager.add({ type: "error", title: "The backup failed", description: reason });
  } finally {
    if (waiting !== undefined) toastManager.close(waiting);
    set({ running: false });
  }
}

/** Forgets the last backup, for tests. */
export function resetBackup(): void {
  set(INITIAL);
}
