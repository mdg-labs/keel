import { toastManager } from "@/components/ui/toast";
import type { Executed_Serialize } from "@/lib/bindings.gen";
import { undoSession, undoStack } from "./instance";

/**
 * Shows a toast for a destructive command the user has just run, with the `Executed` the core
 * answered it with. When the command left an inverse that is the next undo, the toast offers
 * "Undo", which runs exactly that inverse; the toast goes away when other commands have been run
 * since, so its action never undoes anything else. A command without an inverse, or one that was
 * not recorded, gets a plain toast.
 */
export function announceDestructive(
  executed: Executed_Serialize,
  message: { title: string; description?: string },
): void {
  const id = executed.command_id;
  if (!executed.inverse || !undoStack.isNext(id)) {
    toastManager.add(message);
    return;
  }
  const stop = undoStack.subscribe(() => {
    if (!undoStack.isNext(id)) toastManager.close(toast);
  });
  const toast = toastManager.add({
    ...message,
    actionProps: {
      children: "Undo",
      onClick: () => {
        toastManager.close(toast);
        void undoSession.undo(id);
      },
    },
    onClose: stop,
  });
}
