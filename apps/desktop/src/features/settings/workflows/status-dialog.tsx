import { type FormEvent, useState } from "react";
import { FormField } from "@/components/form-field";
import { closeUnlessPending } from "@/components/pending-dialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "@/components/ui/dialog";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import type { StatusCategory, Status_Serialize, WorkflowId } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";
import { CategorySelect, ColorSelect } from "./status-controls";
import { refusalOf, STATUS_COLORS } from "./workflow-data";

/**
 * The dialog that adds a status to a workflow (last in its order), or, with `status`, renames
 * that one. It is mounted while it is open, and `onClose` unmounts it. The core's refusal (a name
 * another status has) is shown at the name, and editing the name clears it.
 * It cannot be dismissed while the command runs. An added status starts with the category
 * `initialCategory`, "In progress" when there is none.
 */
export function StatusDialog({
  workflowId,
  status,
  initialCategory = "in_progress",
  onClose,
}: {
  workflowId: WorkflowId;
  status?: Status_Serialize;
  initialCategory?: StatusCategory;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState(status?.name ?? "");
  const [category, setCategory] = useState<StatusCategory>(initialCategory);
  const [color, setColor] = useState<string>(STATUS_COLORS[1].value);
  const [error, setError] = useState<string | null>(null);
  const renaming = status !== undefined;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") {
      setError("Enter a name.");
      return;
    }
    setError(null);
    try {
      await command.mutateAsync(
        renaming
          ? { type: "rename_status", status: status.id, name: name.trim() }
          : {
              type: "add_status",
              workflow: workflowId,
              name: name.trim(),
              category,
              color,
              after: null,
            },
      );
      onClose();
    } catch (failure) {
      // An added status may be there, so the form does not offer it again (`execute` says why).
      // A rename sent again leaves the same name.
      if (!renaming && isOutcomeUnknown(failure)) {
        onClose();
        return;
      }
      setError(refusalOf(failure));
    }
  }

  return (
    <Dialog
      onOpenChange={closeUnlessPending(command.isPending, (open) => {
        if (!open) onClose();
      })}
      open
    >
      <DialogPopup closeProps={{ disabled: command.isPending }}>
        <DialogHeader>
          <DialogTitle>{renaming ? "Rename status" : "Add status"}</DialogTitle>
          <DialogDescription>
            {renaming
              ? "Items keep the status; only its name changes."
              : "The status is added at the end of the workflow."}
          </DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>
            <div className="flex flex-col gap-4">
              <FormField error={error ?? undefined} label="Status name">
                <Input
                  aria-invalid={error !== null || undefined}
                  aria-label="Status name"
                  autoFocus
                  onChange={(event) => {
                    setName(event.target.value);
                    setError(null);
                  }}
                  value={name}
                />
              </FormField>
              {renaming ? null : (
                <div className="grid grid-cols-2 gap-4">
                  <FormField label="Category">
                    <CategorySelect label="Category" onChange={setCategory} value={category} />
                  </FormField>
                  <FormField label="Colour">
                    <ColorSelect label="Colour" onChange={setColor} value={color} />
                  </FormField>
                </div>
              )}
            </div>
          </DialogPanel>
          <DialogFooter>
            <DialogClose disabled={command.isPending} render={<Button variant="outline" />}>
              Cancel
            </DialogClose>
            <Button disabled={command.isPending} type="submit">
              {renaming ? "Rename" : "Add status"}
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
