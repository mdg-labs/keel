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

function NameForm({
  initialName,
  submitLabel,
  pending,
  setPending,
  onSubmit,
}: {
  initialName: string;
  submitLabel: string;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onSubmit: (name: string) => Promise<void>;
}) {
  const [name, setName] = useState(initialName);
  const [missing, setMissing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const trimmed = name.trim();
    setMissing(trimmed === "");
    setFailure(null);
    if (trimmed === "") return;
    setPending(true);
    try {
      await onSubmit(trimmed);
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={missing ? "Enter a name." : undefined} label="Name">
            <Input
              aria-invalid={missing}
              aria-label="Name"
              autoFocus
              onChange={(event) => {
                setName(event.target.value);
                setMissing(false);
                setFailure(null);
              }}
              value={name}
            />
          </FormField>
          {failure ? <FormError>{failure}</FormError> : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button disabled={pending} type="submit">
          {submitLabel}
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * A dialog that asks for the name of a workspace. `onSubmit` gets the trimmed name; when it
 * rejects, its message is shown in the dialog, which stays open. The form starts over each time
 * the dialog opens. It cannot be dismissed while `onSubmit` runs.
 */
export function NameDialog({
  open,
  onOpenChange,
  title,
  description,
  initialName = "",
  submitLabel,
  onSubmit,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: string;
  initialName?: string;
  submitLabel: string;
  onSubmit: (name: string) => Promise<void>;
}) {
  const dialog = usePendingDialog(onOpenChange);
  return (
    <Dialog onOpenChange={dialog.onOpenChange} open={open}>
      <DialogPopup closeProps={{ disabled: dialog.pending }}>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <NameForm
          initialName={initialName}
          onSubmit={onSubmit}
          pending={dialog.pending}
          setPending={dialog.setPending}
          submitLabel={submitLabel}
        />
      </DialogPopup>
    </Dialog>
  );
}
