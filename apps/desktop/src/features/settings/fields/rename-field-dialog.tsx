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
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";

/**
 * The "Rename field" dialog; it is mounted while it is open, and `onClose` unmounts it. The
 * core's refusal (a name another live field has) is shown at the name, and editing the name
 * clears it. The name cannot be edited while the command runs, and the dialog cannot be
 * dismissed.
 */
export function RenameFieldDialog({
  field,
  onClose,
}: {
  field: FieldDef_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState(field.name);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") {
      setError("Enter a name.");
      return;
    }
    setError(null);
    try {
      await command.mutateAsync({ type: "rename_field", field: field.id, name: name.trim() });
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
          <DialogTitle>Rename field</DialogTitle>
          <DialogDescription>Items keep their values; only the name changes.</DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>
            <FormField error={error ?? undefined} label="Field name">
              <Input
                aria-invalid={error !== null || undefined}
                aria-label="Field name"
                autoFocus
                onChange={(event) => {
                  setName(event.target.value);
                  setError(null);
                }}
                readOnly={command.isPending}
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
