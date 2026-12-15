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

function KeyPrefixForm({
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
  const [key, setKey] = useState(project.key);
  const [keyError, setKeyError] = useState<string | undefined>(undefined);
  const [formError, setFormError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setKeyError(undefined);
    setFormError(null);
    setPending(true);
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
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField
            description="2 to 10 letters; lower case is changed to capitals. No other project, deleted ones included, can have the same prefix. An old key stops finding its item if another project takes the old prefix."
            error={keyError}
            label="Key prefix"
          >
            <Input
              aria-invalid={keyError !== undefined}
              aria-label="Key prefix"
              autoFocus
              onChange={(event) => {
                setKey(event.target.value);
                setKeyError(undefined);
              }}
              value={key}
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
          Change key prefix
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "Change key prefix" dialog. Every item of the project gets the new prefix in its key, and
 * the old keys keep resolving unless another project takes the old prefix; the change has no undo. A refusal of the core about the prefix
 * (not 2 to 10 letters, or taken by another project) is shown at the input and goes when the
 * input is edited; the dialog is
 * mounted while it is open, so each opening starts from the project's current prefix. It cannot
 * be dismissed while the command runs.
 */
export function KeyPrefixDialog({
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
          <DialogTitle>Change key prefix</DialogTitle>
          <DialogDescription>
            Every item of {project.title} gets the new prefix in its key, old keys still find their
            items, and this cannot be undone with Ctrl+Z.
          </DialogDescription>
        </DialogHeader>
        <KeyPrefixForm onDone={onClose} pending={pending} project={project} setPending={setPending} />
      </DialogPopup>
    </Dialog>
  );
}
