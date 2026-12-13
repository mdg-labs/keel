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

function NameForm({
  initialName,
  submitLabel,
  onSubmit,
}: {
  initialName: string;
  submitLabel: string;
  onSubmit: (name: string) => Promise<void>;
}) {
  const [name, setName] = useState(initialName);
  const [missing, setMissing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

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
          <Field>
            <FieldLabel>Name</FieldLabel>
            <Input
              aria-invalid={missing}
              aria-label="Name"
              autoFocus
              onChange={(event) => setName(event.target.value)}
              value={name}
            />
            <FieldError match={missing}>Enter a name.</FieldError>
          </Field>
          {failure ? (
            <p className="text-destructive-foreground text-sm" role="alert">
              {failure}
            </p>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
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
 * the dialog opens.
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
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <NameForm initialName={initialName} onSubmit={onSubmit} submitLabel={submitLabel} />
      </DialogPopup>
    </Dialog>
  );
}
