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
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { NewStatus } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { cn } from "@/lib/utils";
import { useCoreCommand } from "@/lib/use-core";
import { CategorySelect, ColorSelect } from "./status-controls";
import { refusalOf, STATUS_COLORS } from "./workflow-data";

type Draft = NewStatus & { key: number };

/** Whether the statuses give the workflow what the core requires: a `todo` and a `done` status. */
function hasRequiredCategories(statuses: readonly NewStatus[]): boolean {
  return (
    statuses.some((status) => status.category === "todo") &&
    statuses.some((status) => status.category === "done")
  );
}

function CreateWorkflowForm({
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
  const [nextKey, setNextKey] = useState(3);
  const [statuses, setStatuses] = useState<Draft[]>([
    { key: 1, name: "To do", category: "todo", color: STATUS_COLORS[0].value },
    { key: 2, name: "Done", category: "done", color: STATUS_COLORS[2].value },
  ]);
  const [error, setError] = useState<string | null>(null);

  const categoriesMissing = !hasRequiredCategories(statuses);
  const incomplete =
    name.trim() === "" || statuses.some((status) => status.name.trim() === "");

  function change(key: number, patch: Partial<NewStatus>) {
    setStatuses((previous) =>
      previous.map((status) => (status.key === key ? { ...status, ...patch } : status)),
    );
    setError(null);
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (incomplete || categoriesMissing) return;
    setError(null);
    setPending(true);
    try {
      await command.mutateAsync({
        type: "create_workflow",
        name: name.trim(),
        statuses: statuses.map((status) => ({
          name: status.name.trim(),
          category: status.category,
          color: status.color,
        })),
      });
      onClose();
    } catch (failure) {
      // The workflow may be there, so the form does not offer it again (`execute` says why).
      if (isOutcomeUnknown(failure)) {
        onClose();
        return;
      }
      setError(refusalOf(failure));
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField label="Workflow name">
            <Input
              aria-label="Workflow name"
              autoFocus
              onChange={(event) => setName(event.target.value)}
              value={name}
            />
          </FormField>
          <fieldset className="flex flex-col gap-2">
            <legend className={cn("mb-1", GROUP_LABEL)}>Statuses</legend>
            {statuses.map((status, index) => (
              <div className="grid grid-cols-[1fr_9rem_8rem_auto] items-center gap-2" key={status.key}>
                <Input
                  aria-label={`Status ${index + 1} name`}
                  onChange={(event) => change(status.key, { name: event.target.value })}
                  value={status.name}
                />
                <CategorySelect
                  label={`Status ${index + 1} category`}
                  onChange={(category) => change(status.key, { category })}
                  value={status.category}
                />
                <ColorSelect
                  label={`Status ${index + 1} colour`}
                  onChange={(color) => change(status.key, { color })}
                  value={status.color}
                />
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <Button
                        aria-label={`Remove status ${index + 1}`}
                        disabled={statuses.length === 1}
                        onClick={() => {
                          setStatuses((previous) => previous.filter((s) => s.key !== status.key));
                          setError(null);
                        }}
                        size="icon"
                        type="button"
                        variant="ghost"
                      />
                    }
                  >
                    <XIcon />
                  </TooltipTrigger>
                  <TooltipPopup>Remove status</TooltipPopup>
                </Tooltip>
              </div>
            ))}
            <div>
              <Button
                onClick={() => {
                  setStatuses((previous) => [
                    ...previous,
                    {
                      key: nextKey,
                      name: "",
                      category: "in_progress",
                      color: STATUS_COLORS[1].value,
                    },
                  ]);
                  setNextKey(nextKey + 1);
                  setError(null);
                }}
                size="sm"
                type="button"
                variant="outline"
              >
                <PlusIcon />
                Add status
              </Button>
            </div>
            {categoriesMissing ? (
              <FormError>A workflow needs at least one To do and one Done status.</FormError>
            ) : null}
            {error ? <FormError>{error}</FormError> : null}
          </fieldset>
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button
          disabled={pending || incomplete || categoriesMissing}
          type="submit"
        >
          Create workflow
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The "New workflow" dialog: a name and the statuses it starts with, at least a `todo` and a
 * `done`. The core's refusal is about the statuses and is shown with them; editing a status
 * clears it. It cannot be dismissed while the command runs.
 */
export function CreateWorkflowDialog({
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
          <DialogTitle>New workflow</DialogTitle>
          <DialogDescription>
            Name the workflow and list the statuses an item moves through, in order.
          </DialogDescription>
        </DialogHeader>
        <CreateWorkflowForm
          onClose={() => onOpenChange(false)}
          pending={dialog.pending}
          setPending={dialog.setPending}
        />
      </DialogPopup>
    </Dialog>
  );
}
