// Looking for a newer release and installing it (the updater plugin). The state is one for the
// whole app, since the check at start, the notice, Settings and the dialog all show it. Nothing
// is downloaded or installed except by `installUpdate`, which only a click calls, and the plugin
// refuses a package that Keel's updater key did not sign.
import type { QueryClient } from "@tanstack/react-query";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { useSyncExternalStore } from "react";
import { commands } from "@/lib/bindings.gen";
import { settle, workspaceInfo } from "@/lib/core";

const CHECK_TIMEOUT = 30_000;
// The limit of a whole download, so that a connection that stalls ends in a failure and not in a
// dialog that never closes.
const DOWNLOAD_TIMEOUT = 10 * 60_000;

export type UpdateActivity =
  | { type: "idle" }
  | { type: "checking" }
  | { type: "up_to_date" }
  | { type: "downloading"; received: number; total: number | null }
  | { type: "installing" }
  | { type: "failed"; stage: "check" | "download" | "install"; reason: string };

export interface UpdaterState {
  /** Whether this build looks for updates; `null` until the shell has said. */
  enabled: boolean | null;
  /** The newer version the last answered check found. */
  version: string | null;
  activity: UpdateActivity;
}

const INITIAL: UpdaterState = { enabled: null, version: null, activity: { type: "idle" } };

let state = INITIAL;
/** The plugin's handle of `state.version`; none after a failed install, which may drop it. */
let found: Update | null = null;
let startedCheck = false;
const listeners = new Set<() => void>();

function set(next: Partial<UpdaterState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useUpdater(): UpdaterState {
  return useSyncExternalStore(subscribe, () => state);
}

export function isUpdaterBusy({ activity }: UpdaterState): boolean {
  return ["checking", "downloading", "installing"].includes(activity.type);
}

/** Whether an update is downloading or installing, when nothing that takes input opens. */
export function isUpdateInstalling(): boolean {
  return state.activity.type === "downloading" || state.activity.type === "installing";
}

const reasonOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Plain words for a failure, above the plugin's own message. */
export function describeFailure(
  stage: "check" | "download" | "install",
  reason: string,
): string {
  // A request error names its address, and a download's address can carry a signature of its own.
  const message = reason.replace(/https?:\/\/\S+/g, "");
  if (/signature|minisign|signed for version/i.test(message)) {
    return "The update's signature was refused, so nothing was installed.";
  }
  if (stage === "download") return "The update could not be downloaded.";
  if (stage === "install") return "The update could not be installed.";
  if (/error sending request/i.test(reason)) {
    return "The update server could not be reached. Check your internet connection.";
  }
  if (/valid release JSON/i.test(reason)) return "The update server has no release to offer.";
  return "Keel could not check for updates.";
}

async function findUpdate(): Promise<Update | null> {
  const next = await check({ timeout: CHECK_TIMEOUT });
  found?.close().catch((error: unknown) => console.warn("Could not release an update:", error));
  found = next;
  set({ version: next?.version ?? null });
  return next;
}

/** Asks for a newer release. A `silent` check that fails leaves no trace but the console. */
export async function checkForUpdates({ silent = false } = {}): Promise<void> {
  if (isUpdaterBusy(state)) return;
  set({ activity: { type: "checking" } });
  try {
    if (state.enabled === null) set({ enabled: (await commands.appInfo()).checks_for_updates });
    if (!state.enabled) {
      set({ activity: { type: "idle" } });
      return;
    }
    const update = await findUpdate();
    set({ activity: { type: update ? "idle" : "up_to_date" } });
  } catch (error) {
    if (silent) {
      console.warn("Could not check for updates:", error);
      set({ activity: { type: "idle" } });
    } else {
      set({ activity: { type: "failed", stage: "check", reason: reasonOf(error) } });
    }
  }
}

/** The one check after start; nothing waits for it. */
export function checkForUpdatesAtStart(): void {
  if (startedCheck) return;
  startedCheck = true;
  void checkForUpdates({ silent: true });
}

/** Opens the workspace again after an update that had closed it was not installed. */
async function reopen(client: QueryClient): Promise<void> {
  // The plugin hides the window before it starts the installer.
  try {
    await getCurrentWindow().show();
  } catch (error) {
    console.error("Could not show the window again:", error);
  }
  try {
    await workspaceInfo(true);
  } catch (error) {
    // The shell keeps the error, and the queries below ask for it and show it.
    console.error("Could not open the workspace again:", error);
  }
  void client.invalidateQueries();
}

/** Downloads the newer version, closes the workspace, installs it and restarts into it. */
export async function installUpdate(client: QueryClient): Promise<void> {
  if (isUpdaterBusy(state) || !state.version) return;
  let received = 0;
  let total: number | null = null;
  set({ activity: { type: "downloading", received, total } });
  let update: Update;
  try {
    const current = found ?? (await findUpdate());
    if (!current) {
      set({ activity: { type: "up_to_date" } });
      return;
    }
    update = current;
    await update.download(
      (event: DownloadEvent) => {
        if (event.event === "Started") total = event.data.contentLength ?? null;
        else if (event.event === "Progress") received += event.data.chunkLength;
        else return;
        set({ activity: { type: "downloading", received, total } });
      },
      { timeout: DOWNLOAD_TIMEOUT },
    );
  } catch (error) {
    set({ activity: { type: "failed", stage: "download", reason: reasonOf(error) } });
    return;
  }

  set({ activity: { type: "installing" } });
  let closed = false;
  try {
    await settle(commands.updatePrepare());
    closed = true;
    // On Windows the installer takes over here: it ends the app and starts the new version.
    await update.install();
    await relaunch();
  } catch (error) {
    found = null;
    if (closed) await reopen(client);
    set({ activity: { type: "failed", stage: "install", reason: reasonOf(error) } });
  }
}

/** Closes the report of a failed download or install; the newer version stays offered. */
export function dismissUpdateFailure(): void {
  if (state.activity.type === "failed") set({ activity: { type: "idle" } });
}

/** Forgets every check, for tests. */
export function resetUpdater(): void {
  found = null;
  startedCheck = false;
  set(INITIAL);
}
