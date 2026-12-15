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
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { refusalOf } from "./workflow-data";

/**
 * The "Rename workflow" dialog; it is mounted while it is open, and `onClose` unmounts it. An
 * error shown at the name goes when the name is edited. It cannot be dismissed while the command
 * runs.
 */
export function RenameWorkflowDialog({
  workflow,
  onClose,
}: {
  workflow: Workflow_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState(workflow.name);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") {
      setError("Enter a name.");
      return;
    }
    setError(null);
    try {
      await command.mutateAsync({ type: "rename_workflow", id: workflow.id, name: name.trim() });
      onClose();
    } catch (failure) {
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
          <DialogTitle>Rename workflow</DialogTitle>
          <DialogDescription>The name is shown wherever the workflow is listed.</DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>
            <FormField error={error ?? undefined} label="Workflow name">
              <Input
                aria-invalid={error !== null || undefined}
                aria-label="Workflow name"
                autoFocus
                onChange={(event) => {
                  setName(event.target.value);
                  setError(null);
                }}
                value={name}
              />
            </FormField>
          </DialogPanel>
          <DialogFooter>
            <DialogClose disabled={command.isPending} render={<Button variant="outline" />}>
              Cancel
            </DialogClose>
            <Button disabled={command.isPending} type="submit">
              Rename
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
