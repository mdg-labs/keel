import { toastManager } from "@/components/ui/toast";
import {
  type Client,
  type CommandError_Serialize,
  commands,
  type Command_Deserialize,
  type Executed_Serialize,
  type Query_Deserialize,
  type QueryResult_Serialize,
  type SyncedFolder,
  type WorkspaceId,
  type WorkspaceInfo_Serialize,
  type WorkspaceSummary_Serialize,
} from "./bindings.gen";

const READ_ONLY_MESSAGE = "This workspace was written by a newer version of Keel and can only be read.";

const OLDER_WRITERS: Record<Client, string> = {
  app: "the desktop app",
  cli: "the keel command line",
  mcp: "the keel-mcp server",
  system: "another process",
};

/** Why a workspace that an older Keel holds is read-only, and what to do about it. */
export function olderWriterMessage(writer: Client): string {
  return `An older version of Keel (${OLDER_WRITERS[writer]}) had it open when Keel opened it. Close that one and restart Keel to make changes here.`;
}

/** The core's notice of a damaged snapshot, which names the files, as a sentence. */
export function damagedSnapshotMessage(notice: string): string {
  return `${notice.charAt(0).toUpperCase()}${notice.slice(1)}.`;
}

/**
 * Why a request to the core gave no result. Three kinds, told apart by `kind` (ADR-0008):
 *
 * - `keel`: the core ran the request and refused it or failed; `error` is the shell's
 *   `CommandError`, an object with a `kind` and the `message` to show.
 * - `read_only`: the app did not send the command because the open workspace is read-only (see
 *   `execute`); `error` is `null`. A command the core refused for that reason is a `keel` error
 *   whose `error.kind` is `read_only`; `readOnly` is true for both.
 * - `framework`: anything else. Tauri rejects an unknown command, an argument that does not
 *   deserialize or a lost webview with a plain string or an `Error`, and the core answering with
 *   another kind of result than the query is documented to give is one too. `error` is `null`.
 */
export class CoreError extends Error {
  readonly kind: "keel" | "read_only" | "framework";
  readonly error: CommandError_Serialize | null;

  private constructor(
    kind: "keel" | "read_only" | "framework",
    message: string,
    error: CommandError_Serialize | null,
    options?: ErrorOptions,
  ) {
    super(message, options);
    this.name = "CoreError";
    this.kind = kind;
    this.error = error;
  }

  static keel(error: CommandError_Serialize): CoreError {
    return new CoreError("keel", error.message, error);
  }

  /** The refusal of a command that was not sent, because the open workspace is read-only. */
  static readOnlyWorkspace(olderWriter?: Client, damagedSnapshot?: string | null): CoreError {
    const message = damagedSnapshot
      ? damagedSnapshotMessage(damagedSnapshot)
      : olderWriter
        ? olderWriterMessage(olderWriter)
        : READ_ONLY_MESSAGE;
    return new CoreError("read_only", message, null);
  }

  static framework(message: string, cause?: unknown): CoreError {
    return new CoreError("framework", message, null, { cause });
  }

  /** The workspace can be read and not changed: a newer Keel wrote it, or an older one holds it. */
  get readOnly(): boolean {
    return this.kind === "read_only" || this.error?.kind === "read_only";
  }

  /** The open workspace was closed by a failure; only opening it again helps. */
  get workspaceClosed(): boolean {
    return this.error?.kind === "workspace_closed";
  }

  /**
   * The write of a command failed and it cannot be told whether the command was made. It is not
   * said to have failed, and not offered again where a second run would add a second thing.
   */
  get outcomeUnknown(): boolean {
    return (
      this.error?.kind === "outcome_unknown" ||
      (this.error?.kind === "workspace_closed" && this.error.outcome_unknown)
    );
  }

  /**
   * The request was meant for a workspace that is no longer the open one, because the app switched
   * before the shell ran it; the shell ran nothing. It says nothing about the workspace that is
   * open now.
   */
  get workspaceLeft(): boolean {
    return this.error?.kind === "workspace_changed";
  }
}

type ClosedListener = (error: CoreError) => void;
const closedListeners = new Set<ClosedListener>();

/**
 * Counts the workspaces the app has switched to. A request that was made before a switch is about
 * the workspace that was open then, so what it reports of that workspace (that it was closed) is
 * no longer news once another one is open.
 */
let switches = 0;

/** How many calls of `openWorkspace` have started and not yet settled. */
let switchesUnderWay = 0;

/** Called when the last switch under way has settled. */
const switchSettledWaiters = new Set<() => void>();

/**
 * The ID of the workspace the app was last told is open, by `workspaceInfo` or `openWorkspace`;
 * every request names it, so that the shell can refuse one that was sent for a workspace it has
 * since left. `null` until the app has been told one, and the shell then runs a request on the
 * open workspace. While a switch is under way it is still the old workspace's: a request sent
 * then is for the workspace that was open when it was sent.
 */
let openWorkspaceId: WorkspaceId | null = null;

type SwitchListener = () => void;
const switchListeners = new Set<SwitchListener>();

/**
 * Calls `listener` each time the app has switched to another workspace, before the call that made
 * the switch returns, until the returned function is called.
 */
export function onWorkspaceSwitched(listener: SwitchListener): () => void {
  switchListeners.add(listener);
  return () => {
    switchListeners.delete(listener);
  };
}

/**
 * Whether a switch to another workspace is under way: `openWorkspace` has asked the shell and the
 * shell has not answered. The shell may already have the new workspace open then, while the app
 * still holds what belongs to the old one; a request that must not reach either (an undo) waits
 * for the answer.
 */
export function workspaceSwitchUnderWay(): boolean {
  return switchesUnderWay > 0;
}

/** The number of switches so far; a value read before a request and after it tells whether one happened. */
export function workspaceSwitches(): number {
  return switches;
}

/**
 * Calls `listener` with every request that is answered as a closed workspace, until the returned
 * function is called.
 */
export function onWorkspaceClosed(listener: ClosedListener): () => void {
  closedListeners.add(listener);
  return () => {
    closedListeners.delete(listener);
  };
}

function isTypedError(error: unknown): error is CommandError_Serialize {
  return (
    typeof error === "object" &&
    error !== null &&
    "kind" in error &&
    typeof error.kind === "string" &&
    "message" in error &&
    typeof error.message === "string"
  );
}

type Settled<T, E> = { status: "ok"; data: T } | { status: "error"; error: E };

/**
 * Settles the call of a generated binding into its value or a `CoreError`. The bindings give
 * `{ status: "error", error }` for a rejection that is not an `Error`; an `error` that is an object
 * with a `kind` is the typed error of the command, anything else a framework failure. A rejection
 * with an `Error` (the bindings rethrow it) is a framework failure as well.
 */
export async function settle<T, E>(request: Promise<Settled<T, E>>): Promise<T> {
  const asked = switches;
  let result: Settled<T, E>;
  try {
    result = await request;
  } catch (error) {
    throw CoreError.framework(`The command did not finish: ${String(error)}`, error);
  }
  if (result.status === "ok") return result.data;
  if (isTypedError(result.error)) {
    const failure = CoreError.keel(result.error);
    if (failure.workspaceClosed && asked === switches) {
      for (const listener of closedListeners) listener(failure);
    }
    throw failure;
  }
  throw CoreError.framework(
    `The app could not run the command: ${String(result.error)}`,
    result.error,
  );
}

/** Whether `failure` is of a write whose outcome is not known (`CoreError.outcomeUnknown`). */
export function isOutcomeUnknown(failure: unknown): failure is CoreError {
  return failure instanceof CoreError && failure.outcomeUnknown;
}

const RECOVERED_TOAST = "write-recovered";
const UNKNOWN_TOAST = "write-outcome-unknown";

/** A toast about a write that stays until it is dismissed, one of each `id` at a time. */
function announceWrite(id: string, type: "warning" | "error", title: string, description: string): void {
  toastManager.add({
    id,
    type,
    title,
    description,
    timeout: 0,
    actionProps: { children: "Dismiss", onClick: () => toastManager.close(id) },
  });
}

/** The failure the toast of `announceOutcomeUnknown` is about: the latest one announced. */
let announcedUnknown: CoreError | undefined;

/**
 * Tells the user that it cannot be told whether a change was made. `title` names the change
 * where the caller knows what it was.
 */
export function announceOutcomeUnknown(
  failure: CoreError,
  title = "It is not known whether the change was made",
): void {
  announcedUnknown = failure;
  announceWrite(UNKNOWN_TOAST, "error", title, failure.message);
}

/**
 * Closes that toast while it is about `failure`, for a caller that tells of this outcome itself.
 * Every write shares the one toast, so one that has since come to tell of another write stays.
 */
export function closeOutcomeUnknown(failure: CoreError): void {
  if (announcedUnknown === failure) toastManager.close(UNKNOWN_TOAST);
}

type UnknownListener = (failure: CoreError) => void;
const unknownListeners = new Set<UnknownListener>();

/**
 * Calls `listener` with every write of the open workspace whose outcome is not known, until the
 * returned function is called. Undo forgets its stacks then: the next undo would otherwise take
 * back an older command while the latest one may stand.
 */
export function onOutcomeUnknown(listener: UnknownListener): () => void {
  unknownListeners.add(listener);
  return () => {
    unknownListeners.delete(listener);
  };
}

/**
 * Settles a call that runs a command (`settle`). A command that was made although its write
 * failed (`recovered`) is answered with what it did, as made, and a toast says that saving it
 * failed. A write whose outcome is not known is thrown, after `onOutcomeUnknown` has been told.
 * A workspace that was switched away from meanwhile is left unsaid.
 */
export async function settleWrite(
  request: Promise<Settled<Executed_Serialize, CommandError_Serialize>>,
): Promise<Executed_Serialize> {
  const asked = switches;
  try {
    return await settle(request);
  } catch (failure) {
    if (failure instanceof CoreError && failure.error?.kind === "recovered") {
      if (asked === switches) {
        announceWrite(
          RECOVERED_TOAST,
          "warning",
          "The change was made, but saving it failed",
          failure.error.message,
        );
      }
      return failure.error.executed;
    }
    if (asked === switches && isOutcomeUnknown(failure)) {
      for (const listener of unknownListeners) listener(failure);
    }
    throw failure;
  }
}

type ExecutedListener = (executed: Executed_Serialize, command: Command_Deserialize) => void;
const executedListeners = new Set<ExecutedListener>();

/**
 * Calls `listener` with every command `execute` has run and the core answered, until the returned
 * function is called. Undo records the inverse of each one this way, so that a command is
 * recorded wherever in the app it was sent from. A command whose answer arrives after the app
 * switched to another workspace is about the workspace that was left and is not announced.
 */
export function onCommandExecuted(listener: ExecutedListener): () => void {
  executedListeners.add(listener);
  return () => {
    executedListeners.delete(listener);
  };
}

/**
 * Whether the open workspace is read-only, as the last answer of `workspaceInfo` or
 * `openWorkspace` that describes it said. The rule: the flag is the open workspace's, so it
 * changes only when the shell has answered that a workspace is open.
 *
 * - `openWorkspace` sets it from its answer, which is the new workspace, and leaves it alone when
 *   it fails, since the old workspace stays open then. While a switch is under way it still holds
 *   the old workspace's value: a command sent before the answer is judged by the workspace that
 *   was open when it was sent, and the core stays the authority (a command it refuses as
 *   read-only is shown as refused all the same).
 * - `workspaceInfo` sets it too, unless a switch started, ended or was under way while it ran: its
 *   answer may then describe either workspace.
 */
let workspaceReadOnly = false;
/** The older Keel that holds the open workspace, set with `workspaceReadOnly`. */
let olderWriter: Client | undefined;
/** The notice of the open workspace's damaged snapshot, set with `workspaceReadOnly`. */
let damagedSnapshot: string | null | undefined;

/**
 * Forgets what the answers said: the workspace is taken as writable and none is known as open, as
 * before the first answer.
 */
export function resetWorkspaceReadOnly(): void {
  workspaceReadOnly = false;
  olderWriter = undefined;
  damagedSnapshot = undefined;
  openWorkspaceId = null;
}

const READ_ONLY_TOAST = "workspace-read-only";

/**
 * Tells the user that a command was refused because the workspace is read-only. The toast has a
 * fixed ID, so refusals in a row keep one toast on screen instead of a pile of equal ones.
 */
function announceReadOnly(refused: CoreError): void {
  toastManager.add({
    id: READ_ONLY_TOAST,
    type: "error",
    title: "This workspace is read-only",
    description: refused.message,
  });
}

/**
 * Runs a core command as the app's author and gives what the core answers. A command is not sent
 * while the open workspace is read-only (`workspaceReadOnly`). A refusal as read-only, early or
 * answered by the core, shows one toast and is thrown for the caller to place. A command that was
 * made although its write failed succeeds here (`settleWrite`); one whose outcome is not known
 * shows one toast and is thrown.
 */
export async function execute(command: Command_Deserialize): Promise<Executed_Serialize> {
  if (workspaceReadOnly) {
    const refused = CoreError.readOnlyWorkspace(olderWriter, damagedSnapshot);
    announceReadOnly(refused);
    throw refused;
  }
  const asked = switches;
  let executed: Executed_Serialize;
  try {
    executed = await settleWrite(commands.coreExecute(openWorkspaceId, command));
  } catch (failure) {
    if (failure instanceof CoreError && failure.readOnly) announceReadOnly(failure);
    if (asked === switches && isOutcomeUnknown(failure)) announceOutcomeUnknown(failure);
    throw failure;
  }
  if (asked === switches) {
    for (const listener of executedListeners) listener(executed, command);
  }
  return executed;
}

/**
 * Runs a command that undoes or redoes an earlier one. It is not announced to `onCommandExecuted`
 * and refused without a toast while the workspace is read-only: an undo reports its own failure.
 */
export function replay(command: Command_Deserialize): Promise<Executed_Serialize> {
  if (workspaceReadOnly) {
    return Promise.reject(CoreError.readOnlyWorkspace(olderWriter, damagedSnapshot));
  }
  return settleWrite(commands.coreExecute(openWorkspaceId, command));
}

/** Resolves once no switch to another workspace is under way. */
function switchSettled(): Promise<void> {
  if (switchesUnderWay === 0) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      switchSettledWaiters.delete(done);
      resolve();
    };
    switchSettledWaiters.add(done);
  });
}

/**
 * Asks the core a query. A query that the shell refuses because it was sent for a workspace the
 * app has since left is asked again for the workspace that is open once the switch has settled,
 * so that what it answers belongs to the workspace on screen and the refusal is never shown. A
 * query is only a read, and the second ask is refused like any other when the ID is still not the
 * open workspace's.
 */
export async function query(question: Query_Deserialize): Promise<QueryResult_Serialize> {
  try {
    return await settle(commands.coreQuery(openWorkspaceId, question));
  } catch (failure) {
    if (!(failure instanceof CoreError) || !failure.workspaceLeft) throw failure;
    await switchSettled();
    return settle(commands.coreQuery(openWorkspaceId, question));
  }
}

/** The kinds of answer the core gives (`QueryResult`). */
export type AnswerKind = QueryResult_Serialize["type"];

/** The value of the answer of kind `K`. */
export type Answer<K extends AnswerKind> = Extract<QueryResult_Serialize, { type: K }>["value"];

/**
 * Asks the core a query and gives the answer of the kind the query is documented to give. An
 * answer of another kind is a framework failure, never an empty value.
 */
export async function ask<K extends AnswerKind>(
  question: Query_Deserialize,
  kind: K,
): Promise<Answer<K>> {
  const result = await query(question);
  if (result.type !== kind) {
    throw CoreError.framework(
      `The core answered ${question.type} with ${result.type}, not ${kind}`,
    );
  }
  return result.value as Answer<K>;
}

/**
 * The open workspace and the person the app acts as (`workspace_info`). With `retry` set, opening
 * runs once more when it has failed.
 */
export async function workspaceInfo(retry: boolean): Promise<WorkspaceInfo_Serialize> {
  const asked = switches;
  const quiet = switchesUnderWay === 0;
  const info = await settle(commands.workspaceInfo(retry));
  if (quiet && switchesUnderWay === 0 && asked === switches) {
    workspaceReadOnly = info.read_only === true;
    olderWriter = info.older_writer;
    damagedSnapshot = info.damaged_snapshot;
    openWorkspaceId = info.workspace.id;
  }
  return info;
}

/** The workspaces of the data folder, with their names and states (`workspaces_list`). */
export function listWorkspaces(): Promise<WorkspaceSummary_Serialize[]> {
  return settle(commands.workspacesList());
}

/** The open workspace as `listWorkspaces` lists one (`workspace_current`). */
export function currentWorkspace(): Promise<WorkspaceSummary_Serialize> {
  return settle(commands.workspaceCurrent());
}

/** Creates a workspace named `name` in the data folder; it does not open it (`workspace_create`). */
export function createWorkspace(name: string): Promise<WorkspaceSummary_Serialize> {
  return settle(commands.workspaceCreate(name));
}

/**
 * Opens the workspace `id` and gives what `workspace_info` gives for it. When it cannot be opened
 * the open workspace stays open and the call fails. Once it has worked, requests that were made
 * before are about the workspace that was left (see `workspaceSwitches`). From the call until it
 * has settled, `workspaceSwitchUnderWay` is true.
 */
export async function openWorkspace(id: WorkspaceId): Promise<WorkspaceInfo_Serialize> {
  switchesUnderWay += 1;
  try {
    const info = await settle(commands.workspaceOpen(id));
    switches += 1;
    workspaceReadOnly = info.read_only === true;
    olderWriter = info.older_writer;
    damagedSnapshot = info.damaged_snapshot;
    openWorkspaceId = info.workspace.id;
    for (const listener of switchListeners) listener();
    return info;
  } finally {
    switchesUnderWay -= 1;
    if (switchesUnderWay === 0) for (const waiter of [...switchSettledWaiters]) waiter();
  }
}

/**
 * The OneDrive or Dropbox folder the data folder lies in, or `null` when it lies in neither
 * (`data_dir_hazard`).
 */
export function dataDirHazard(): Promise<SyncedFolder | null> {
  return settle(commands.dataDirHazard());
}
