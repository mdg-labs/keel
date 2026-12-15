import { type FormEvent, useState } from "react";
import { FormError, FormField } from "@/components/form-field";
import { usePendingDialog } from "@/components/pending-dialog";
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
import type { Node_Serialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { refusedField, useProjectCommand } from "./project-data";

function RenameForm({
  project,
  pending,
  setPending,
  onDone,
}: {
  project: Node_Serialize;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onDone: () => void;
}) {
  const command = useProjectCommand();
  const [name, setName] = useState(project.title);
  const [nameError, setNameError] = useState<string | undefined>(undefined);
  const [formError, setFormError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setNameError(undefined);
    setFormError(null);
    setPending(true);
    try {
      const done = await command.run({ type: "rename_project", id: project.id, name: name.trim() });
      if (done) onDone();
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : String(failure);
      if (failure instanceof CoreError && refusedField(failure) === "name") setNameError(message);
      else setFormError(message);
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={nameError} label="Name">
            <Input
              aria-invalid={nameError !== undefined}
              aria-label="Name"
              autoFocus
              onChange={(event) => {
                setName(event.target.value);
                setNameError(undefined);
              }}
              value={name}
            />
          </FormField>
          {formError ? <FormError>{formError}</FormError> : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button disabled={pending} type="submit">
          Rename
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "Rename project" dialog. The key prefix does not change. A refusal of the core about the
 * name is shown at the name and goes when the name is edited; the dialog is mounted while it is open, so each opening starts from
 * the project's current name. It cannot be dismissed while the command runs.
 */
export function RenameProjectDialog({
  project,
  onClose,
}: {
  project: Node_Serialize;
  onClose: () => void;
}) {
  const { pending, setPending, onOpenChange } = usePendingDialog((open) => {
    if (!open) onClose();
  });
  return (
    <Dialog onOpenChange={onOpenChange} open>
      <DialogPopup closeProps={{ disabled: pending }}>
        <DialogHeader>
          <DialogTitle>Rename project</DialogTitle>
          <DialogDescription>
            The key prefix {project.key} stays; only the name changes.
          </DialogDescription>
        </DialogHeader>
        <RenameForm onDone={onClose} pending={pending} project={project} setPending={setPending} />
      </DialogPopup>
    </Dialog>
  );
}
