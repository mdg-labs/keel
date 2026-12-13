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
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { FormField } from "./form-field";
import { refusedField, useProjectCommand } from "./project-data";

function RenameForm({ project, onDone }: { project: Node_Serialize; onDone: () => void }) {
  const command = useProjectCommand();
  const [name, setName] = useState(project.title);
  const [nameError, setNameError] = useState<string | undefined>(undefined);
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setNameError(undefined);
    setFormError(null);
    setSubmitting(true);
    try {
      const done = await command.run({ type: "rename_project", id: project.id, name: name.trim() });
      if (done) onDone();
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : String(failure);
      if (failure instanceof CoreError && refusedField(failure) === "name") setNameError(message);
      else setFormError(message);
    } finally {
      setSubmitting(false);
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
              onChange={(event) => setName(event.target.value)}
              value={name}
            />
          </FormField>
          {formError ? (
            <p className="text-destructive-foreground text-sm" role="alert">
              {formError}
            </p>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
        <Button disabled={submitting} type="submit">
          Rename
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "Rename project" dialog. The key prefix does not change. A refusal of the core about the
 * name is shown at the name; the dialog is mounted while it is open, so each opening starts from
 * the project's current name.
 */
export function RenameProjectDialog({
  project,
  onClose,
}: {
  project: Node_Serialize;
  onClose: () => void;
}) {
  return (
    <Dialog
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open
    >
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>Rename project</DialogTitle>
          <DialogDescription>
            The key prefix {project.key} stays; only the name changes.
          </DialogDescription>
        </DialogHeader>
        <RenameForm onDone={onClose} project={project} />
      </DialogPopup>
    </Dialog>
  );
}
