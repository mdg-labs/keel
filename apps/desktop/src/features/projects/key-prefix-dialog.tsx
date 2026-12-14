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

function KeyPrefixForm({ project, onDone }: { project: Node_Serialize; onDone: () => void }) {
  const command = useProjectCommand();
  const [key, setKey] = useState(project.key);
  const [keyError, setKeyError] = useState<string | undefined>(undefined);
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setKeyError(undefined);
    setFormError(null);
    setSubmitting(true);
    try {
      const done = await command.run({
        type: "set_project_key_prefix",
        project: project.id,
        key_prefix: key.trim(),
      });
      if (done) onDone();
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : String(failure);
      if (failure instanceof CoreError && refusedField(failure) === "key") setKeyError(message);
      else setFormError(message);
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField
            description="2 to 10 letters; lower case is changed to capitals. No other project, deleted ones included, can have the same prefix."
            error={keyError}
            label="Key prefix"
          >
            <Input
              aria-invalid={keyError !== undefined}
              aria-label="Key prefix"
              autoFocus
              onChange={(event) => setKey(event.target.value)}
              value={key}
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
          Change key prefix
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "Change key prefix" dialog. Every item of the project gets the new prefix in its key, and
 * the old keys keep resolving; the change has no undo. A refusal of the core about the prefix
 * (not 2 to 10 letters, or taken by another project) is shown at the input; the dialog is
 * mounted while it is open, so each opening starts from the project's current prefix.
 */
export function KeyPrefixDialog({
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
          <DialogTitle>Change key prefix</DialogTitle>
          <DialogDescription>
            The key of every item of {project.title} changes to the new prefix with the same
            number: {project.key}-12 becomes, for example, NEW-12. Old keys still find their
            items, unless another project takes the old prefix. This cannot be undone with Ctrl+Z.
          </DialogDescription>
        </DialogHeader>
        <KeyPrefixForm onDone={onClose} project={project} />
      </DialogPopup>
    </Dialog>
  );
}
