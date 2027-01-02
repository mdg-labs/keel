import { type FormEvent, useState } from "react";
import { FormError, FormField } from "@/components/form-field";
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
import type { Person_Serialize } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";

/** The core's refusal of a blank name (`PersonError::EmptyDisplayName`, as a validation error). */
const ABOUT_NAME = /^invalid: the display name is empty$/;

/** The core's refusal of an email (`PersonError::InvalidEmail`, as a validation error). */
const ABOUT_EMAIL = /^invalid: the email /;

/** Where a refusal is shown: at a field, or as a message for the whole action. */
type Refusal = { at: "name" | "email" | "action"; text: string };

/**
 * The dialog that adds a human person, or edits `person`; it is mounted while it is open, and
 * `onClose` unmounts it. The core's refusals of a blank name and of an email are shown at their
 * fields. Editing a field clears the refusal shown at it; a refusal of the action stays until
 * the next submit.
 * It cannot be dismissed while the command runs.
 */
export function PersonDialog({
  person,
  onClose,
}: {
  person?: Person_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState(person?.display_name ?? "");
  const [email, setEmail] = useState(person?.email ?? "");
  const [refusal, setRefusal] = useState<Refusal | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    // An email left as it was stored is sent back as it was, so a stored one that the core would
    // refuse as new is still kept.
    const unchanged = person !== undefined && email === (person.email ?? "");
    const address = unchanged ? person.email : email.trim() === "" ? null : email.trim();
    setRefusal(null);
    try {
      await command.mutateAsync(
        person
          ? { type: "update_person", id: person.id, display_name: name.trim(), email: address }
          : { type: "create_person", kind: "human", display_name: name.trim(), email: address },
      );
      onClose();
    } catch (failure) {
      // A new person may be there, so the form does not offer them again (`execute` says why).
      // An edit sent again leaves the same person.
      if (person === undefined && isOutcomeUnknown(failure)) {
        onClose();
        return;
      }
      const text = refusalOf(failure);
      setRefusal({
        at: ABOUT_NAME.test(text) ? "name" : ABOUT_EMAIL.test(text) ? "email" : "action",
        text,
      });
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
          <DialogTitle>{person ? "Edit person" : "New person"}</DialogTitle>
          <DialogDescription>
            {person
              ? "Items keep their assignments; only the name and the email change."
              : "A person can be assigned to items."}
          </DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>
            <div className="flex flex-col gap-4">
              <FormField error={refusal?.at === "name" ? refusal.text : undefined} label="Name">
                <Input
                  aria-invalid={refusal?.at === "name" || undefined}
                  aria-label="Name"
                  autoFocus
                  onChange={(event) => {
                    setName(event.target.value);
                    setRefusal((current) => (current?.at === "name" ? null : current));
                  }}
                  value={name}
                />
              </FormField>
              <FormField error={refusal?.at === "email" ? refusal.text : undefined} label="Email">
                <Input
                  aria-invalid={refusal?.at === "email" || undefined}
                  aria-label="Email"
                  placeholder="Optional"
                  onChange={(event) => {
                    setEmail(event.target.value);
                    setRefusal((current) => (current?.at === "email" ? null : current));
                  }}
                  value={email}
                />
              </FormField>
              {refusal?.at === "action" ? <FormError>{refusal.text}</FormError> : null}
            </div>
          </DialogPanel>
          <DialogFooter>
            <DialogClose disabled={command.isPending} render={<Button variant="outline" />}>
              Cancel
            </DialogClose>
            <Button disabled={command.isPending} type="submit">
              {person ? "Save" : "Create person"}
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
