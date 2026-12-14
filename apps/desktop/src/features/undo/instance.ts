import { toastManager } from "@/components/ui/toast";
import type { Executed_Serialize } from "@/lib/bindings.gen";
import { replay, workspaceSwitchUnderWay } from "@/lib/core";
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

function showFailure(direction: UndoDirection, error: unknown) {
  toastManager.add({
    type: "error",
    title: direction === "undo" ? "Could not undo" : "Could not redo",
    description: error instanceof Error ? error.message : String(error),
  });
}

/** The undo and redo stacks of the app session, and what runs them. */
export const undoStack = new UndoStack();
export const undoSession = new UndoSession(undoStack, {
  replay,
  failed: showFailure,
  replayed: (executed) => replayedListener?.(executed),
  switching: workspaceSwitchUnderWay,
});
