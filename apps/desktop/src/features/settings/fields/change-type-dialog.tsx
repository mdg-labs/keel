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
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { DroppedValue, FieldDef_Serialize, FieldType } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { DroppedValuesReport, droppedValuesOf } from "./dropped-values-report";
import { FIELD_TYPES, typeLabel } from "./field-data";

/** The result of a type change that ran: the type the field has now and what it cleared. */
type Outcome = { type: FieldType; dropped: DroppedValue[] };

/**
 * The "Change type" dialog; it is mounted while it is open, and `onClose` unmounts it. The
 * confirmation sends `ChangeFieldType`; once the core has run it the dialog reports what the
 * change cleared. The core's refusal is shown in the dialog and nothing else changes. The dialog
 * cannot be dismissed while the command runs, so that the report of a change that cannot be undone
 * is always shown.
 */
export function ChangeTypeDialog({
  field,
  onClose,
}: {
  field: FieldDef_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [type, setType] = useState<FieldType>(field.field_type);
  const [error, setError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const current = field.field_type;
  const choices = FIELD_TYPES.map((candidate) => ({
    value: candidate.value,
    label: candidate.value === current ? `${candidate.label} (current)` : candidate.label,
  }));

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (type === current) return;
    setError(null);
    try {
      const executed = await command.mutateAsync({
        type: "change_field_type",
        field: field.id,
        new_type: type,
      });
      setOutcome({ type, dropped: droppedValuesOf(executed.changed) });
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
        {outcome ? (
          <>
            <DialogHeader>
              <DialogTitle>Type changed to {typeLabel(outcome.type)}</DialogTitle>
              <DialogDescription>
                {outcome.dropped.length === 0
                  ? `"${field.name}" is now a ${typeLabel(outcome.type)} field, and no value was cleared.`
                  : `"${field.name}" is now a ${typeLabel(outcome.type)} field, and ${outcome.dropped.length} ${
                      outcome.dropped.length === 1 ? "value was" : "values were"
                    } cleared because the new type has no counterpart for ${
                      outcome.dropped.length === 1 ? "it" : "them"
                    }.`}
              </DialogDescription>
            </DialogHeader>
            {outcome.dropped.length > 0 ? (
              <DialogPanel>
                <DroppedValuesReport dropped={outcome.dropped} />
              </DialogPanel>
            ) : null}
            <DialogFooter>
              <DialogClose render={<Button />}>Close</DialogClose>
            </DialogFooter>
          </>
        ) : (
          <>
            <DialogHeader>
              <DialogTitle>Change type of "{field.name}"</DialogTitle>
              <DialogDescription>
                Each value, deleted items included, is converted when the new type has a counterpart
                for it and cleared when it has none, and this cannot be undone with Ctrl+Z.
              </DialogDescription>
            </DialogHeader>
            <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
              <DialogPanel>
                <FormField
                  description="The options of a select field stay on the field."
                  error={error ?? undefined}
                  label="New type"
                >
                  <Select
                    items={choices}
                    onValueChange={(next) => {
                      if (next !== null) setType(next as FieldType);
                    }}
                    value={type}
                  >
                    <SelectTrigger aria-invalid={error !== null || undefined} aria-label="New type">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectPopup>
                      {choices.map((candidate) => (
                        <SelectItem key={candidate.value} value={candidate.value}>
                          {candidate.label}
                        </SelectItem>
                      ))}
                    </SelectPopup>
                  </Select>
                </FormField>
              </DialogPanel>
              <DialogFooter>
                <DialogClose disabled={command.isPending} render={<Button variant="outline" />}>
                  Cancel
                </DialogClose>
                <Button
                  disabled={type === current || command.isPending}
                  loading={command.isPending}
                  type="submit"
                >
                  Change type
                </Button>
              </DialogFooter>
            </Form>
          </>
        )}
      </DialogPopup>
    </Dialog>
  );
}
