import { useQueryClient } from "@tanstack/react-query";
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
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { CoreError, isOutcomeUnknown } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreQuery } from "@/lib/use-core";
import {
  defaultWorkflow,
  type ProjectField,
  refusedField,
  suggestKeyPrefix,
  useProjectCommand,
} from "./project-data";

function CreateProjectForm({
  workflows,
  refreshError,
  pending,
  setPending,
  onRetry,
  onCreated,
}: {
  workflows: Workflow_Serialize[];
  refreshError: CoreError | null;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onRetry: () => void;
  onCreated: (projectId: string | null) => void;
}) {
  const client = useQueryClient();
  const command = useProjectCommand();
  const [name, setName] = useState("");
  const [key, setKey] = useState("");
  // The key follows the name until the user types one.
  const [keyEdited, setKeyEdited] = useState(false);
  const [workflow, setWorkflow] = useState<string | null>(() => defaultWorkflow(workflows)?.id ?? null);
  const [errors, setErrors] = useState<Partial<Record<ProjectField, string>>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const live = workflows.filter((candidate) => !candidate.tombstone);
  const items = live.map((candidate) => ({ value: candidate.id, label: candidate.name }));

  /** Drops the refusal shown at `field`, once that field is edited. */
  function clearError(field: ProjectField) {
    setErrors((previous) => {
      const next = { ...previous };
      delete next[field];
      return next;
    });
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    setErrors({});
    setFormError(null);
    setPending(true);
    try {
      const done = await command.run({
        type: "create_project",
        name: name.trim(),
        key_prefix: key.trim(),
        ...(workflow !== null ? { workflow } : {}),
      });
      if (!done) return;
      // The page of the new project looks it up in the list the sidebar shows: have that list
      // include it before going there.
      await client.refetchQueries({ queryKey: coreQueryKey({ type: "list_projects" }), exact: true });
      onCreated(done.created.find((entity) => entity.type === "project")?.id ?? null);
    } catch (failure) {
      // The project may be there, so the form does not offer it again (`execute` says why).
      if (isOutcomeUnknown(failure)) {
        onCreated(null);
        return;
      }
      const at = failure instanceof CoreError ? refusedField(failure) : null;
      const message = failure instanceof Error ? failure.message : String(failure);
      if (at) setErrors({ [at]: message });
      else setFormError(message);
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={errors.name} label="Name">
            <Input
              aria-invalid={errors.name !== undefined}
              aria-label="Name"
              autoFocus
              onChange={(event) => {
                setName(event.target.value);
                clearError("name");
                if (!keyEdited) {
                  setKey(suggestKeyPrefix(event.target.value));
                  clearError("key");
                }
              }}
              value={name}
            />
          </FormField>
          <FormField
            description="2 to 10 letters. Every item of the project is keyed with it, as in KEEL-1."
            error={errors.key}
            label="Key prefix"
          >
            <Input
              aria-invalid={errors.key !== undefined}
              aria-label="Key prefix"
              onChange={(event) => {
                setKey(event.target.value);
                setKeyEdited(true);
                clearError("key");
              }}
              value={key}
            />
          </FormField>
          <FormField error={errors.workflow} label="Workflow">
            <Select
              disabled={items.length === 0}
              items={items}
              onValueChange={(next) => {
                if (next === null) return;
                setWorkflow(next);
                clearError("workflow");
              }}
              value={workflow}
            >
              <SelectTrigger aria-invalid={errors.workflow !== undefined} aria-label="Workflow">
                <SelectValue placeholder="No workflow available" />
              </SelectTrigger>
              <SelectPopup>
                {items.map((item) => (
                  <SelectItem key={item.value} value={item.value}>
                    {item.label}
                  </SelectItem>
                ))}
              </SelectPopup>
            </Select>
          </FormField>
          {formError ? <FormError>{formError}</FormError> : null}
          {refreshError ? (
            <ErrorState
              error={refreshError}
              onRetry={onRetry}
              title="The workflows could not be refreshed"
            />
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button disabled={pending} type="submit">
          Create project
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The form, once the workflows are loaded. A refresh of them that failed keeps the form and what
 * was typed in it, with the error beside it; only a first load that failed replaces the form.
 */
function DialogBody({
  pending,
  setPending,
  onCreated,
}: {
  pending: boolean;
  setPending: (pending: boolean) => void;
  onCreated: (projectId: string | null) => void;
}) {
  const workflows = useCoreQuery({ type: "list_workflows" }, "workflows");
  if (workflows.data === undefined) {
    if (workflows.isError) {
      return (
        <DialogPanel>
          <ErrorState
            error={workflows.error}
            onRetry={() => void workflows.refetch()}
            title="The form could not be loaded"
          />
        </DialogPanel>
      );
    }
    return (
      <DialogPanel>
        <div aria-label="Loading the form" className="flex flex-col gap-3" role="status">
          <Skeleton className="h-8 w-full" />
          <Skeleton className="h-8 w-full" />
          <Skeleton className="h-8 w-full" />
        </div>
      </DialogPanel>
    );
  }
  return (
    <CreateProjectForm
      onCreated={onCreated}
      onRetry={() => void workflows.refetch()}
      pending={pending}
      refreshError={workflows.error}
      setPending={setPending}
      workflows={workflows.data}
    />
  );
}

/**
 * The "New project" dialog: a name, a key prefix that follows the name until it is edited, and
 * the workflow, which starts as the one the core gives a project without one (the oldest live
 * workflow). The core's refusals are shown at the input they are about, and editing an input
 * clears the one shown at it; `onCreated` gets the ID
 * of the new project once the project list includes it. It cannot be dismissed while the project
 * is created and the list read again.
 */
export function CreateProjectDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (projectId: string | null) => void;
}) {
  const dialog = usePendingDialog(onOpenChange);
  return (
    <Dialog onOpenChange={dialog.onOpenChange} open={open}>
      <DialogPopup closeProps={{ disabled: dialog.pending }}>
        <DialogHeader>
          <DialogTitle>New project</DialogTitle>
          <DialogDescription>
            A project holds the epics, tasks and subtasks of one piece of work.
          </DialogDescription>
        </DialogHeader>
        <DialogBody
          onCreated={(projectId) => {
            onOpenChange(false);
            onCreated(projectId);
          }}
          pending={dialog.pending}
          setPending={dialog.setPending}
        />
      </DialogPopup>
    </Dialog>
  );
}
