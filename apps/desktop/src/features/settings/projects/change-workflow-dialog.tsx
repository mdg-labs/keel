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
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { liveStatuses, refusalOf, useWorkflowData } from "@/features/settings/workflows/workflow-data";
import { ErrorState } from "@/features/shell/states";
import type { Node_Serialize, StatusId, WorkflowId } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { suggestStatus, useStatusUsage } from "./status-usage";

/** The status names of a workflow as the options of a select. */
function StatusOptions({ statuses }: { statuses: { id: StatusId; name: string; color: string }[] }) {
  return statuses.map((status) => (
    <SelectItem key={status.id} value={status.id}>
      <span className="flex items-center gap-2">
        <span
          aria-hidden
          className="size-2 shrink-0 rounded-full"
          style={{ backgroundColor: status.color }}
        />
        {status.name}
      </span>
    </SelectItem>
  ));
}

/**
 * The "Change workflow" dialog of a project: the workflow to follow from now on, and for every
 * status the project's items are shown with, the status of the new workflow they move to. A
 * choice is started from the status of the same name, then the first of the same category; the
 * dialog cannot be confirmed while a row has none. The core's refusal is shown in the dialog. It is
 * mounted while it is open, and `onClose` unmounts it. It cannot be dismissed while the command
 * runs.
 */
export function ChangeWorkflowDialog({
  project,
  onClose,
}: {
  project: Node_Serialize;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const workflows = useWorkflowData();
  const current = workflows.workflows.find((workflow) => workflow.id === project.workflow);
  const currentStatuses = current ? liveStatuses(current) : [];
  const usage = useStatusUsage(project.id, currentStatuses);

  const [target, setTarget] = useState<WorkflowId | null>(null);
  // The statuses chosen by hand, for the workflow they were chosen against.
  const [chosen, setChosen] = useState<{
    workflow: WorkflowId;
    values: Record<StatusId, StatusId>;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const others = workflows.workflows.filter((workflow) => workflow.id !== project.workflow);
  const targetWorkflow = others.find((workflow) => workflow.id === target);
  const targetStatuses = targetWorkflow ? liveStatuses(targetWorkflow) : [];

  const rows = usage.used.map(({ status, count }) => ({
    status,
    count,
    to:
      (chosen?.workflow === target ? chosen?.values[status.id] : undefined) ??
      suggestStatus(status, targetStatuses),
  }));
  const complete = targetWorkflow !== undefined && rows.every((row) => row.to !== null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!targetWorkflow || !complete) return;
    setError(null);
    const mapping: Record<StatusId, StatusId> = {};
    for (const row of rows) {
      if (row.to !== null) mapping[row.status.id] = row.to;
    }
    try {
      await command.mutateAsync({
        type: "set_project_workflow",
        project: project.id,
        workflow: targetWorkflow.id,
        mapping,
      });
      onClose();
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  let body;
  if (workflows.isPending || (current !== undefined && usage.isPending && usage.error === null)) {
    body = (
      <div aria-label="Loading the statuses in use" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-8 w-full" />
        <Skeleton className="h-8 w-full" />
      </div>
    );
  } else if (workflows.error || usage.error) {
    body = (
      <ErrorState
        error={workflows.error ?? usage.error ?? { message: "" }}
        onRetry={() => {
          workflows.refetch();
          usage.refetch();
        }}
        title="The statuses in use could not be loaded"
      />
    );
  } else if (!current) {
    body = <p className="text-muted-foreground text-sm">This project follows no workflow.</p>;
  } else if (others.length === 0) {
    body = (
      <p className="text-muted-foreground text-sm">
        There is no other workflow to switch to. Create one in the workflow settings first.
      </p>
    );
  } else {
    body = (
      <div className="flex flex-col gap-4">
        <FormField label="New workflow">
          <Select
            items={others.map((workflow) => ({ value: workflow.id, label: workflow.name }))}
            onValueChange={(next) => setTarget(next)}
            value={target}
          >
            <SelectTrigger aria-label="New workflow">
              <SelectValue placeholder="Choose a workflow" />
            </SelectTrigger>
            <SelectPopup>
              {others.map((workflow) => (
                <SelectItem key={workflow.id} value={workflow.id}>
                  {workflow.name}
                </SelectItem>
              ))}
            </SelectPopup>
          </Select>
        </FormField>
        {rows.length === 0 ? (
          <p className="text-muted-foreground text-sm">
            No item of this project has a status, so there is nothing to map.
          </p>
        ) : (
          <ul className="flex flex-col gap-2">
            {rows.map((row) => (
              <li className="flex items-center gap-3" key={row.status.id}>
                <span className="min-w-0 flex-1 truncate text-sm">
                  {row.status.name}
                  <span className="text-muted-foreground">
                    {" "}
                    ({row.count} {row.count === 1 ? "item" : "items"})
                  </span>
                </span>
                <div className="w-48">
                  <Select
                    disabled={targetWorkflow === undefined}
                    items={targetStatuses.map((status) => ({ value: status.id, label: status.name }))}
                    onValueChange={(next) => {
                      if (next === null || !targetWorkflow) return;
                      setChosen({
                        workflow: targetWorkflow.id,
                        values: {
                          ...(chosen?.workflow === targetWorkflow.id ? chosen.values : {}),
                          [row.status.id]: next,
                        },
                      });
                    }}
                    value={row.to}
                  >
                    <SelectTrigger aria-label={`New status for ${row.status.name}`}>
                      <SelectValue placeholder="Choose a status" />
                    </SelectTrigger>
                    <SelectPopup>
                      <StatusOptions statuses={targetStatuses} />
                    </SelectPopup>
                  </Select>
                </div>
              </li>
            ))}
          </ul>
        )}
        {error ? <FormError>{error}</FormError> : null}
      </div>
    );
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
          <DialogTitle>Change workflow</DialogTitle>
          <DialogDescription>
            Every item of {project.title} moves to the status you choose for its current one, and
            this cannot be undone with Ctrl+Z.
          </DialogDescription>
        </DialogHeader>
        <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
          <DialogPanel>{body}</DialogPanel>
          <DialogFooter>
            <DialogClose disabled={command.isPending} render={<Button variant="outline" />}>
              Cancel
            </DialogClose>
            <Button disabled={!complete || command.isPending} type="submit">
              Change workflow
            </Button>
          </DialogFooter>
        </Form>
      </DialogPopup>
    </Dialog>
  );
}
