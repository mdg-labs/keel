// Importing a CSV file into a project: the file dialog, the shell's plan and apply, and what is
// told of them. The state is one for the whole app, since the project menu and the command palette
// start an import and `ImportDialog` shows it.
import type { QueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { toastManager } from "@/components/ui/toast";
import { isUpdateInstalling } from "@/features/shell/updater";
import { undoSession, undoStack } from "@/features/undo/instance";
import { folderName } from "@/features/workspaces/use-workspaces";
import {
  commands,
  type CsvImportPreview_Serialize,
  type CsvPositionMapping,
  type Node_Serialize,
  type WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import { announceOutcomeUnknown, CoreError, settle, workspaceSwitches } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";

export type ImportProject = Pick<Node_Serialize, "id" | "title">;

/** What a column was chosen to be read as; `target: ""` leaves it out. */
export type Choice = { column: string; target: string };

export type OpenImport = {
  step: "open";
  project: ImportProject;
  /** `null` when the file dialog failed; `planFailure` says why. */
  file: string | null;
  /** The columns a target was chosen for, by their place in the header. */
  choices: ReadonlyMap<number, Choice>;
  /** The last plan the shell answered. */
  preview: CsvImportPreview_Serialize | null;
  planning: boolean;
  /** Why the file could not be planned, or the file dialog shown. */
  planFailure: string | null;
  applying: boolean;
  /** Why the import failed. The shell has dropped the plan then, so the file is checked again. */
  applyFailure: string | null;
  /** What there is to say of a write that failed; the file is not offered for import again. */
  report: Report | null;
};

export type Report =
  /** The tasks are written although writing them reported an error. */
  | { type: "written"; tasks: number; failure: string }
  /** It cannot be told whether the tasks were written. */
  | { type: "unknown"; message: string };

export type ImportState = { step: "idle" } | { step: "choosing" } | OpenImport;

let state: ImportState = { step: "idle" };
/** Counts the imports that were started or dropped: what an earlier one is answered is void. */
let started = 0;
/** Counts the plans that were asked for: the answer of an earlier one is void. */
let asked = 0;
let calls: Promise<unknown> = Promise.resolve();
const listeners = new Set<() => void>();

function set(next: ImportState) {
  state = next;
  for (const listener of listeners) listener();
}

function update(next: Partial<OpenImport>) {
  if (state.step === "open") set({ ...state, ...next });
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useImport(): ImportState {
  return useSyncExternalStore(subscribe, () => state);
}

const reasonOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * Sends the shell's import calls one after another, so that a plan or a discard never overtakes
 * an earlier one and the plan the shell keeps is the last one asked for.
 */
function inTurn<T>(call: () => Promise<T>): Promise<T> {
  const next = calls.then(call);
  calls = next.catch(() => undefined);
  return next;
}

function mappingOf(choices: ReadonlyMap<number, Choice>): CsvPositionMapping[] {
  return [...choices]
    .sort(([a], [b]) => a - b)
    .map(([position, { column, target }]) => ({ position, column, target }));
}

/** Asks the shell for the plan of the chosen file as the columns are chosen now. */
export function planImport(): void {
  if (state.step !== "open" || state.file === null || state.applying) return;
  const { file, project, choices } = state;
  const request = ++asked;
  update({ planning: true, planFailure: null, applyFailure: null });
  void inTurn(async () =>
    // A plan that was asked for again, or dropped, before its turn is not made.
    request === asked
      ? await settle(commands.importCsvPlan(file, project.id, mappingOf(choices)))
      : null,
  ).then(
    (preview) => {
      if (request === asked && preview) update({ preview, planning: false });
    },
    (error: unknown) => {
      if (request === asked) update({ planning: false, planFailure: reasonOf(error) });
    },
  );
}

/** Reads the column at `position`, called `column`, as `target` and plans again. */
export function chooseTarget(position: number, column: string, target: string): void {
  if (state.step !== "open" || state.applying) return;
  update({ choices: new Map(state.choices).set(position, { column, target }) });
  planImport();
}

/**
 * Asks for a CSV file and shows what importing it into `project` would do. Nothing happens in a
 * workspace that is read-only, while an import is already under way, or while an update downloads
 * or installs.
 */
export async function startImport(client: QueryClient, project: ImportProject): Promise<void> {
  const info = client.getQueryData<WorkspaceInfo_Serialize>(WORKSPACE_INFO_KEY);
  if (state.step !== "idle" || !info || info.read_only || isUpdateInstalling()) return;
  const mine = ++started;
  const switches = workspaceSwitches();
  set({ step: "choosing" });
  const opened = {
    step: "open",
    project,
    choices: new Map<number, Choice>(),
    preview: null,
    planning: false,
    planFailure: null,
    applying: false,
    applyFailure: null,
    report: null,
  } satisfies Omit<OpenImport, "file">;
  let file: string | null = null;
  let failure: string | null = null;
  try {
    file = await open({
      title: "Import tasks from CSV",
      filters: [{ name: "CSV", extensions: ["csv"] }],
      multiple: false,
      directory: false,
    });
  } catch (error) {
    failure = reasonOf(error);
  }
  if (mine !== started) return;
  if (
    (file === null && failure === null) ||
    switches !== workspaceSwitches() ||
    isUpdateInstalling()
  ) {
    set({ step: "idle" });
    return;
  }
  set({ ...opened, file, planFailure: failure });
  planImport();
}

export const tasksCreated = (tasks: number) =>
  tasks === 1 ? "1 task created" : `${tasks} tasks created`;

function announce(tasks: number, file: string) {
  toastManager.add({ type: "success", title: tasksCreated(tasks), description: folderName(file) });
}

/**
 * Imports the previewed plan. It is recorded for undo like a command the app sends itself, so the
 * next undo takes the imported tasks away and not what was done before.
 */
export async function applyImport(): Promise<void> {
  if (state.step !== "open" || state.file === null || state.applying || state.planning) return;
  const { file, project, choices } = state;
  const mine = started;
  const switches = workspaceSwitches();
  update({ applying: true, applyFailure: null });
  try {
    const answer = await inTurn(() =>
      settle(commands.importCsvApply(file, project.id, mappingOf(choices))),
    );
    // A workspace that was switched to meanwhile has stacks of its own.
    const stacksOfThis = switches === workspaceSwitches();
    if (answer.outcome === "unknown") {
      // No inverse is known and the tasks may be there: an undo would take back something older.
      if (stacksOfThis) undoStack.clear();
      if (mine === started) {
        update({ applying: false, report: { type: "unknown", message: answer.message } });
      }
      return;
    }
    const { tasks, executed, failure } = answer;
    if (stacksOfThis) undoSession.record(executed);
    if (failure === null) announce(tasks, file);
    if (mine !== started) return;
    if (failure === null) set({ step: "idle" });
    else update({ applying: false, report: { type: "written", tasks, failure } });
  } catch (error) {
    const reason = reasonOf(error);
    // A closed workspace takes the dialog with it.
    if (error instanceof CoreError && error.workspaceClosed) {
      if (error.outcomeUnknown) {
        announceOutcomeUnknown(error, "It is not known whether the tasks were created");
      } else {
        toastManager.add({ type: "error", title: "The import failed", description: reason });
      }
    }
    if (mine === started) update({ applying: false, applyFailure: reason });
  }
}

/** Forgets the import without asking the shell: its plan went with the workspace it was of. */
export function dropImport(): void {
  started += 1;
  asked += 1;
  set({ step: "idle" });
}

/** Closes the dialog and drops the plan the shell keeps; an import that runs cannot be closed. */
export function closeImport(): void {
  if (state.step !== "open" || state.applying) return;
  dropImport();
  void inTurn(() => settle(commands.importCsvDiscard())).catch((error: unknown) => {
    console.warn("Could not drop the plan of the import:", error);
  });
}

/** Shows the file dialog again after it could not be shown. */
export function retryFileDialog(client: QueryClient): void {
  if (state.step !== "open" || state.applying) return;
  const { project } = state;
  closeImport();
  void startImport(client, project);
}

/** Forgets every import, for tests. */
export function resetImport(): void {
  calls = Promise.resolve();
  dropImport();
}
