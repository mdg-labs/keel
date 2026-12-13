import { type FormEvent, useState } from "react";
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
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { refusalOf } from "./workflow-data";

/** The "Rename workflow" dialog; it is mounted while it is open, and `onClose` unmounts it. */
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
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open
    >
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>Rename workflow</DialogTitle>
          <DialogDescription>The name is shown wherever the workflow is listed.</DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>
            <Field>
              <FieldLabel>Workflow name</FieldLabel>
              <Input
                aria-invalid={error !== null || undefined}
                aria-label="Workflow name"
                autoFocus
                onChange={(event) => setName(event.target.value)}
                value={name}
              />
              {error ? (
                <FieldError match role="alert">
                  {error}
                </FieldError>
              ) : null}
            </Field>
          </DialogPanel>
          <DialogFooter>
            <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
            <Button disabled={command.isPending} type="submit">
              Rename
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
