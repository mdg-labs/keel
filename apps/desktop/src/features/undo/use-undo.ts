import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { onCommandExecuted, onOutcomeUnknown, onWorkspaceSwitched } from "@/lib/core";
import { WORKSPACE_INFO_KEY, WORKSPACES_KEY } from "@/lib/use-core";
import { onUndoReplayed, undoSession, undoStack } from "./instance";

/** Input types that hold no text: a control of one of them has no native undo of its own. */
const NOT_TEXT = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

/** Popups that take the whole window while they are open; the item panel is not one of them. */
const MODAL_DIALOGS = [
  "[data-slot=dialog-popup]",
  "[data-slot=alert-dialog-popup]",
  "[data-slot=command-dialog-popup]",
]
  .map((selector) => `${selector}:not([data-ending-style])`)
  .join(",");

/** Whether the control keeps its native undo: a text input, a textarea or editable content. */
function keepsNativeUndo(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NOT_TEXT.has(target.type);
  return target instanceof HTMLTextAreaElement || target.isContentEditable;
}

/**
 * What a key press asks for: Ctrl+Z undoes, Ctrl+Y and Ctrl+Shift+Z redo. Nothing when focus is in
 * a control that keeps its native undo or while a modal dialog is open (the app's undo is not
 * available behind a dialog), and nothing for a key that is held down.
 */
export function undoKeyAction(event: KeyboardEvent, document: Document): "undo" | "redo" | null {
  if (event.defaultPrevented || event.isComposing || event.repeat) return null;
  if (!event.ctrlKey || event.altKey || event.metaKey) return null;
  const key = event.key.toLowerCase();
  const action =
    key === "z" ? (event.shiftKey ? "redo" : "undo") : key === "y" && !event.shiftKey ? "redo" : null;
  if (!action || keepsNativeUndo(event.target)) return null;
  if (document.querySelector(MODAL_DIALOGS)) return null;
  return action;
}

/**
 * Undo and redo for the shell, mounted while a workspace is open: records the inverse of every
 * command the app runs, runs it on Ctrl+Z and redo on Ctrl+Y or Ctrl+Shift+Z, and forgets all of
 * it when the app switches to another workspace and when the shell goes away (the workspace was
 * closed by a failure). It forgets all of it as well after a write whose outcome is not known.
 */
export function useUndo(): void {
  const client = useQueryClient();

  useEffect(() => {
    // The window's workspace name is not a core query, so `core-changed` does not bring it.
    function readName() {
      void client.resetQueries({ queryKey: WORKSPACES_KEY });
      void client.invalidateQueries({ queryKey: WORKSPACE_INFO_KEY });
    }
    const stops = [
      onCommandExecuted((executed) => undoSession.record(executed)),
      onWorkspaceSwitched(() => undoStack.clear()),
      onOutcomeUnknown((failure) => {
        undoStack.clear();
        // The write may have renamed the workspace. A closed one is read by the window already.
        if (!failure.workspaceClosed) readName();
      }),
      onUndoReplayed((executed) => {
        if (executed.changed.some((entity) => entity.type === "workspace")) readName();
      }),
    ];
    function onKeyDown(event: KeyboardEvent) {
      const action = undoKeyAction(event, document);
      if (!action) return;
      event.preventDefault();
      void (action === "undo" ? undoSession.undo() : undoSession.redo());
    }
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      for (const stop of stops) stop();
      undoStack.clear();
    };
  }, [client]);
}
