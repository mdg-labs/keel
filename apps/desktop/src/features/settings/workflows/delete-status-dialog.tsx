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
import { FormField } from "@/components/form-field";
import { closeUnlessPending } from "@/components/pending-dialog";
import { Button } from "@/components/ui/button";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { StatusId, Status_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { refusalOf } from "./workflow-data";

/**
 * Deleting `status`: the items that hold it move to a status chosen here from the workflow's other
 * live ones, and the dialog cannot be confirmed before one is chosen. The core's refusal is shown
 * at the choice. It is mounted while it is open, and `onClose` unmounts it. It cannot be dismissed
 * while the command runs.
 */
export function DeleteStatusDialog({
  status,
  others,
  onClose,
}: {
  status: Status_Serialize;
  others: readonly Status_Serialize[];
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [target, setTarget] = useState<StatusId | null>(null);
  const [error, setError] = useState<string | null>(null);
  const items = others.map((other) => ({ value: other.id, label: other.name }));

  async function confirm() {
    if (target === null) return;
    setError(null);
    try {
      await command.mutateAsync({ type: "delete_status", status: status.id, move_items_to: target });
      onClose();
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <AlertDialog
      onOpenChange={closeUnlessPending(command.isPending, (open) => {
        if (!open) onClose();
      })}
      open
    >
      <AlertDialogPopup>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete status "{status.name}"?</AlertDialogTitle>
          <AlertDialogDescription>
            Every item with this status, in every project that follows the workflow, moves to the
            status you choose, and this cannot be undone.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <div className="px-6 pb-6">
          <FormField error={error ?? undefined} label="Move items to">
            <Select
              items={items}
              onValueChange={(next) => {
                if (next !== null) setTarget(next);
              }}
              value={target}
            >
              <SelectTrigger aria-invalid={error !== null} aria-label="Move items to">
                <SelectValue placeholder="Choose a status" />
              </SelectTrigger>
              <SelectPopup>
                {others.map((other) => (
                  <SelectItem key={other.id} value={other.id}>
                    <span className="flex items-center gap-2">
                      <span
                        aria-hidden
                        className="size-2 shrink-0 rounded-full"
                        style={{ backgroundColor: other.color }}
                      />
                      {other.name}
                    </span>
                  </SelectItem>
                ))}
              </SelectPopup>
            </Select>
          </FormField>
        </div>
        <AlertDialogFooter>
          <AlertDialogClose disabled={command.isPending} render={<Button variant="outline" />}>
            Cancel
          </AlertDialogClose>
          <Button
            disabled={target === null || command.isPending}
            onClick={() => void confirm()}
            variant="destructive"
          >
            Delete status
          </Button>
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  );
}
