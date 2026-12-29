// Restoring a workspace from a backup file: the open dialog, the command, what follows each of its
// answers, and the opening of the restored workspace. The state is one for the whole app, since the
// switcher, the start screen and the command palette start a restore and `RestoreDialog` shows it,
// which stays while the window behind it closes its workspace and opens it again.
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { toastManager } from "@/components/ui/toast";
import { undoStack } from "@/features/undo/instance";
import {
  commands,
  type WorkspaceInfo_Serialize,
  type WorkspaceRestore_Serialize,
} from "@/lib/bindings.gen";
import { openWorkspace, settle } from "@/lib/core";
import { BACKUP_FILTERS } from "./backup";
import { useShowOpened } from "./use-workspaces";

export type Restored = Extract<WorkspaceRestore_Serialize, { outcome: "restored" }>;

export type RestoreStep =
  | { type: "idle" }
  /** The open dialog is up. */
  | { type: "choosing" }
  | { type: "restoring" }
  | { type: "exists"; file: string; name: string | null; folders: string[] }
  | { type: "in_use"; file: string; message: string }
  | { type: "failed"; reason: string }
  /** The workspace is restored and there is something to tell about it. */
  | { type: "restored"; restored: Restored; openFailure: string | null };

/** What the window that started a restore does with its answer. */
type Follow = {
  client: QueryClient;
  show: (info: WorkspaceInfo_Serialize) => Promise<void>;
};

let step: RestoreStep = { type: "idle" };
let follow: Follow | null = null;
const listeners = new Set<() => void>();

function set(next: RestoreStep) {
  step = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useRestoreStep(): RestoreStep {
  return useSyncExternalStore(subscribe, () => step);
}

const reasonOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Where the open dialog starts: the backups Keel wrote itself when there are any. */
async function startFolder(): Promise<string | undefined> {
  try {
    return (await settle(commands.backupsFolder())) ?? undefined;
  } catch (error) {
    console.warn("Could not tell where Keel's own backups are:", error);
    return undefined;
  }
}

async function run(file: string, setAside: boolean): Promise<void> {
  if (!follow) return;
  const { client, show } = follow;
  set({ type: "restoring" });
  let outcome: WorkspaceRestore_Serialize;
  try {
    outcome = await settle(commands.workspaceRestore(file, setAside));
  } catch (error) {
    // The shell may have closed and opened the workspace again, and a restore can fail after the
    // folder is in place. One that set the folder aside can then leave the restored workspace open
    // under the same ID, where nothing recorded on the replaced document may be undone or redone.
    if (setAside) undoStack.clear();
    void client.invalidateQueries();
    set({ type: "failed", reason: reasonOf(error) });
    return;
  }
  if (outcome.outcome !== "restored") {
    if (setAside) void client.invalidateQueries();
    if (outcome.outcome === "exists") {
      set({ type: "exists", file, name: outcome.name, folders: outcome.folders });
    } else {
      set({ type: "in_use", file, message: outcome.message });
    }
    return;
  }
  let openFailure: string | null = null;
  try {
    await show(await openWorkspace(outcome.workspace));
  } catch (error) {
    openFailure = reasonOf(error);
    void client.invalidateQueries();
  }
  const toTell =
    openFailure !== null ||
    outcome.set_aside.length > 0 ||
    !outcome.attachments_in_backup ||
    outcome.read_only;
  if (toTell) {
    set({ type: "restored", restored: outcome, openFailure });
    return;
  }
  toastManager.add({
    type: "success",
    title: "Workspace restored",
    description: outcome.name ?? undefined,
  });
  set({ type: "idle" });
}

/** Asks for a backup file and restores it. Only one restore runs at a time. */
async function start(next: Follow): Promise<void> {
  if (step.type !== "idle" && step.type !== "failed") return;
  follow = next;
  set({ type: "choosing" });
  let file: string | null;
  try {
    file = await open({
      title: "Restore from a backup",
      defaultPath: await startFolder(),
      filters: BACKUP_FILTERS,
      multiple: false,
      directory: false,
    });
  } catch (error) {
    set({ type: "failed", reason: reasonOf(error) });
    return;
  }
  if (file === null) set({ type: "idle" });
  else await run(file, false);
}

/** The answer to "this workspace already exists": set the folder aside and restore. */
export function setAsideAndRestore(): void {
  if (step.type === "exists" || step.type === "in_use") void run(step.file, true);
}

export function chooseAnotherBackup(): void {
  if (follow) void start(follow);
}

/** Closes what the dialog shows; a restore that runs cannot be dismissed. */
export function dismissRestore(): void {
  if (step.type !== "restoring" && step.type !== "choosing") set({ type: "idle" });
}

/** Starts a restore from the component that offers it. */
export function useRestoreBackup(): () => void {
  const client = useQueryClient();
  const show = useShowOpened();
  return () => void start({ client, show });
}

/** Forgets any restore, for tests. */
export function resetRestore(): void {
  follow = null;
  set({ type: "idle" });
}
