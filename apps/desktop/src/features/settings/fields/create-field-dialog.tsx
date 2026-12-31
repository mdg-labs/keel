import { PlusIcon, XIcon } from "lucide-react";
import { type FormEvent, useState } from "react";
import { FormError, FormField, GROUP_LABEL } from "@/components/form-field";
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
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { FieldType } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";
import { cn } from "@/lib/utils";
import { FIELD_TYPES, hasOptions } from "./field-data";

type Draft = { key: number; name: string };

/** The core's refusals `EmptyOptionName` and `FieldHasNoOptions`, which are about the options. */
const ABOUT_OPTIONS = /^(invalid: )?(an option name is empty|an? \w+ field has no options)$/;

/** Where the core's refusal is shown: the refusals about an option belong to the options. */
type Refusal = { at: "name" | "options"; text: string };

function CreateFieldForm({
  pending,
  setPending,
  onClose,
}: {
  pending: boolean;
  setPending: (pending: boolean) => void;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const [name, setName] = useState("");
  const [type, setType] = useState<FieldType>("text");
  const [nextKey, setNextKey] = useState(3);
  const [options, setOptions] = useState<Draft[]>([
    { key: 1, name: "" },
    { key: 2, name: "" },
  ]);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const selecting = hasOptions(type);

  /** Drops the refusal shown at `at`, once what it is about is edited. */
  function clearRefusal(at: Refusal["at"]) {
    setRefusal((current) => (current?.at === at ? null : current));
  }

  function change(key: number, next: string) {
    setOptions((previous) =>
      previous.map((option) => (option.key === key ? { ...option, name: next } : option)),
    );
    clearRefusal("options");
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") return;
    setRefusal(null);
    setPending(true);
    try {
      await command.mutateAsync({
        type: "create_field",
        name: name.trim(),
        field_type: type,
        options: selecting ? options.map((option) => option.name) : [],
      });
      onClose();
    } catch (failure) {
      // The field may be there, so the form does not offer it again (`execute` says why).
      if (isOutcomeUnknown(failure)) {
        onClose();
        return;
      }
      const text = refusalOf(failure);
      setRefusal({ at: ABOUT_OPTIONS.test(text) ? "options" : "name", text });
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={refusal?.at === "name" ? refusal.text : undefined} label="Field name">
            <Input
              aria-invalid={refusal?.at === "name" || undefined}
              aria-label="Field name"
              autoFocus
              onChange={(event) => {
                setName(event.target.value);
                clearRefusal("name");
              }}
              value={name}
            />
          </FormField>
          <FormField label="Field type">
            <Select
              items={FIELD_TYPES}
              onValueChange={(next) => {
                if (next !== null) setType(next as FieldType);
              }}
              value={type}
            >
              <SelectTrigger aria-label="Field type">
                <SelectValue />
              </SelectTrigger>
              <SelectPopup>
                {FIELD_TYPES.map((candidate) => (
                  <SelectItem key={candidate.value} value={candidate.value}>
                    {candidate.label}
                  </SelectItem>
                ))}
              </SelectPopup>
            </Select>
          </FormField>
          {selecting ? (
            <fieldset className="flex flex-col gap-2">
              <legend className={cn("mb-1", GROUP_LABEL)}>Options</legend>
              {options.map((option, index) => (
                <div className="flex items-center gap-2" key={option.key}>
                  <Input
                    aria-label={`Option ${index + 1} name`}
                    onChange={(event) => change(option.key, event.target.value)}
                    value={option.name}
                  />
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          aria-label={`Remove option ${index + 1}`}
                          onClick={() => {
                            setOptions((previous) =>
                              previous.filter((other) => other.key !== option.key),
                            );
                            clearRefusal("options");
                          }}
                          size="icon"
                          type="button"
                          variant="ghost"
                        />
                      }
                    >
                      <XIcon />
                    </TooltipTrigger>
                    <TooltipPopup>Remove option</TooltipPopup>
                  </Tooltip>
                </div>
              ))}
              <div>
                <Button
                  onClick={() => {
                    setOptions((previous) => [...previous, { key: nextKey, name: "" }]);
                    setNextKey(nextKey + 1);
                    clearRefusal("options");
                  }}
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <PlusIcon />
                  Add option
                </Button>
              </div>
              {refusal?.at === "options" ? <FormError>{refusal.text}</FormError> : null}
            </fieldset>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button disabled={pending || name.trim() === ""} type="submit">
          Create field
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "New field" dialog: a name, a type and, for the select types, the options the field starts
 * with. The field is not enabled for any project yet. The core's refusal is shown at the name or
 * at the options, and editing what it is about clears it. It cannot be dismissed while the
 * command runs.
 */
export function CreateFieldDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const dialog = usePendingDialog(onOpenChange);
  return (
    <Dialog onOpenChange={dialog.onOpenChange} open={open}>
      <DialogPopup closeProps={{ disabled: dialog.pending }}>
        <DialogHeader>
          <DialogTitle>New field</DialogTitle>
          <DialogDescription>
            A new field is not enabled for any project; enable it in the project's settings.
          </DialogDescription>
        </DialogHeader>
        <CreateFieldForm
          onClose={() => onOpenChange(false)}
          pending={dialog.pending}
          setPending={dialog.setPending}
        />
      </DialogPopup>
    </Dialog>
  );
}
