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
import { FormError } from "@/components/form-field";
import { closeUnlessPending } from "@/components/pending-dialog";
import { Button } from "@/components/ui/button";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { Command_Deserialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";

/**
 * A confirmation that runs `command` (a deletion) once confirmed. The core's refusal is shown in
 * the dialog. It is mounted while it is open, and `onClose` unmounts it; `onDone` runs after the
 * command succeeded, before the dialog closes. It cannot be dismissed while the command runs.
 */
export function DeleteDialog({
  title,
  description,
  confirmLabel,
  command,
  onDone,
  onClose,
}: {
  title: string;
  description: string;
  confirmLabel: string;
  command: Command_Deserialize;
  onDone?: () => void;
  onClose: () => void;
}) {
  const run = useCoreCommand();
  const [error, setError] = useState<string | null>(null);

  async function confirm() {
    setError(null);
    try {
      await run.mutateAsync(command);
      onDone?.();
      onClose();
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <AlertDialog
      onOpenChange={closeUnlessPending(run.isPending, (open) => {
        if (!open) onClose();
      })}
      open
    >
      <AlertDialogPopup>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        {error ? <FormError className="px-6 pb-6">{error}</FormError> : null}
        <AlertDialogFooter>
          <AlertDialogClose disabled={run.isPending} render={<Button variant="outline" />}>
            Cancel
          </AlertDialogClose>
          <Button disabled={run.isPending} onClick={() => void confirm()} variant="destructive">
            {confirmLabel}
          </Button>
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  );
}
