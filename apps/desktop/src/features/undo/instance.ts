import { toastManager } from "@/components/ui/toast";
import type { Executed_Serialize } from "@/lib/bindings.gen";
import {
  announceOutcomeUnknown,
  CoreError,
  isOutcomeUnknown,
  replay,
  workspaceSwitchUnderWay,
} from "@/lib/core";
import { type UndoDirection, UndoSession } from "./session";
import { UndoStack } from "./stack";

let replayedListener: ((executed: Executed_Serialize) => void) | null = null;

/**
 * Calls `listener` after an undo or redo has run, replacing the one before; the shell uses it to
 * refresh what no `core-changed` event reaches. Returns the function that removes it.
 */
export function onUndoReplayed(listener: (executed: Executed_Serialize) => void): () => void {
  replayedListener = listener;
  return () => {
    if (replayedListener === listener) replayedListener = null;
  };
}

/**
 * An inverse that the shell refused because the app switched to another workspace after sending
 * it ran nothing, and says nothing about the workspace that is open now: its entry is dropped and
 * no failure is shown over that workspace.
 */
function showFailure(direction: UndoDirection, error: unknown) {
  if (error instanceof CoreError && error.workspaceLeft) return;
  if (isOutcomeUnknown(error)) {
    announceOutcomeUnknown(
      error,
      direction === "undo"
        ? "It is not known whether the change was undone"
        : "It is not known whether the change was redone",
    );
    return;
  }
  toastManager.add({
    type: "error",
    title: direction === "undo" ? "Could not undo" : "Could not redo",
    description: error instanceof Error ? error.message : String(error),
  });
}

/** How long a run goes on before it is said to be under way; most are done at once. */
const SLOW_AFTER = 500;

/** Says that an undo or redo of many changes, such as of an import, is still running. */
function showWait(direction: UndoDirection): () => void {
  let toast: string | undefined;
  const timer = setTimeout(() => {
    toast = toastManager.add({
      type: "loading",
      title: direction === "undo" ? "Undoing…" : "Redoing…",
      timeout: 0,
    });
  }, SLOW_AFTER);
  return () => {
    clearTimeout(timer);
    if (toast !== undefined) toastManager.close(toast);
  };
}

/** The undo and redo stacks of the app session, and what runs them. */
export const undoStack = new UndoStack();
export const undoSession = new UndoSession(undoStack, {
  replay,
  failed: showFailure,
  replayed: (executed) => replayedListener?.(executed),
  switching: workspaceSwitchUnderWay,
  started: showWait,
});
