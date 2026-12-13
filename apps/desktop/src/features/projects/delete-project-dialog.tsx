import { useState } from "react";
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { announceDestructive } from "@/features/undo/announce";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useProjectCommand } from "./project-data";

/**
 * The confirmation before a project is deleted. A deleted project moves to the trash and can be
 * restored from there. It is mounted while it is open; `onClose` unmounts it, and `onDeleted`
 * runs once the core has deleted the project, before that.
 */
export function DeleteProjectDialog({
  project,
  onDeleted,
  onClose,
}: {
  project: Node_Serialize;
  onDeleted: () => void;
  onClose: () => void;
}) {
  const command = useProjectCommand();
  const [error, setError] = useState<string | null>(null);

  async function confirm() {
    setError(null);
    try {
      const done = await command.run({ type: "delete_project", id: project.id });
      if (!done) return;
      announceDestructive(done, { title: `Deleted ${project.title}` });
      onDeleted();
      onClose();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }

  return (
    <AlertDialog
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open
    >
      <AlertDialogPopup>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete {project.title}?</AlertDialogTitle>
          <AlertDialogDescription>
            The project and its items leave the project list. You can restore it from the trash.
          </AlertDialogDescription>
        </AlertDialogHeader>
        {error ? (
          <p className="px-6 pb-6 text-destructive-foreground text-xs" role="alert">
            {error}
          </p>
        ) : null}
        <AlertDialogFooter>
          <AlertDialogClose render={<Button variant="outline" />}>Cancel</AlertDialogClose>
          <Button disabled={command.isPending} onClick={() => void confirm()} variant="destructive">
            Delete project
          </Button>
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  );
}
