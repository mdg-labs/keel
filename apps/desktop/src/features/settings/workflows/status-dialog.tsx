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
import type { StatusCategory, Status_Serialize, WorkflowId } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { CategorySelect, ColorSelect } from "./status-controls";
import { refusalOf, STATUS_COLORS } from "./workflow-data";

/**
 * The dialog that adds a status to a workflow (last in its order), or, with `status`, renames
 * that one. It is mounted while it is open, and `onClose` unmounts it. The core's refusal (a name
 * another status has) is shown at the name.
 */
export function StatusDialog({
  workflowId,
  status,
  onClose,
}: {
  workflowId: WorkflowId;
  status?: Status_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState(status?.name ?? "");
  const [category, setCategory] = useState<StatusCategory>("in_progress");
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
              <Field>
                <FieldLabel>Status name</FieldLabel>
                <Input
                  aria-invalid={error !== null || undefined}
                  aria-label="Status name"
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
              {renaming ? null : (
                <div className="grid grid-cols-2 gap-4">
                  <Field>
                    <FieldLabel>Category</FieldLabel>
                    <CategorySelect label="Category" onChange={setCategory} value={category} />
                  </Field>
                  <Field>
                    <FieldLabel>Colour</FieldLabel>
                    <ColorSelect label="Colour" onChange={setColor} value={color} />
                  </Field>
                </div>
              )}
            </div>
          </DialogPanel>
          <DialogFooter>
            <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
            <Button disabled={command.isPending} type="submit">
              {renaming ? "Rename" : "Add status"}
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
