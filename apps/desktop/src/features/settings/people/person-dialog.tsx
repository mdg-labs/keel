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
import { Field, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { Person_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { isEmail } from "./use-people";

/** The core's refusal of a blank name (`PersonError::EmptyDisplayName`, as a validation error). */
const ABOUT_NAME = /^invalid: the display name is empty$/;

/** Where a refusal is shown: at a field, or as a message for the whole action. */
type Refusal = { at: "name" | "email" | "action"; text: string };

/**
 * The dialog that adds a human person, or edits `person`; it is mounted while it is open, and
 * `onClose` unmounts it. A blank name is the core's refusal and is shown at the name; the email
 * shape is checked here when the email was typed, since the core accepts any text.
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
    const address = email.trim() === "" ? null : email.trim();
    const unchanged = person !== undefined && email === (person.email ?? "");
    if (address !== null && !unchanged && !isEmail(address)) {
      setRefusal({ at: "email", text: "Enter a valid email address, or leave it empty." });
      return;
    }
    setRefusal(null);
    try {
      await command.mutateAsync(
        person
          ? { type: "update_person", id: person.id, display_name: name.trim(), email: address }
          : { type: "create_person", kind: "human", display_name: name.trim(), email: address },
      );
      onClose();
    } catch (failure) {
      const text = refusalOf(failure);
      setRefusal({ at: ABOUT_NAME.test(text) ? "name" : "action", text });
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
              <Field>
                <FieldLabel>Name</FieldLabel>
                <Input
                  aria-invalid={refusal?.at === "name" || undefined}
                  aria-label="Name"
                  autoFocus
                  onChange={(event) => setName(event.target.value)}
                  value={name}
                />
                {refusal?.at === "name" ? (
                  <p className="text-destructive-foreground text-xs" role="alert">
                    {refusal.text}
                  </p>
                ) : null}
              </Field>
              <Field>
                <FieldLabel>Email</FieldLabel>
                <Input
                  aria-invalid={refusal?.at === "email" || undefined}
                  aria-label="Email"
                  placeholder="Optional"
                  onChange={(event) => setEmail(event.target.value)}
                  value={email}
                />
                {refusal?.at === "email" ? (
                  <p className="text-destructive-foreground text-xs" role="alert">
                    {refusal.text}
                  </p>
                ) : null}
              </Field>
              {refusal?.at === "action" ? (
                <p className="text-destructive-foreground text-xs" role="alert">
                  {refusal.text}
                </p>
              ) : null}
            </div>
          </DialogPanel>
          <DialogFooter>
            <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
            <Button disabled={command.isPending} type="submit">
              {person ? "Save" : "Create person"}
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
