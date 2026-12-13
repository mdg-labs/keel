import { useQueryClient } from "@tanstack/react-query";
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
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreQuery } from "@/lib/use-core";
import { FormField } from "./form-field";
import {
  defaultWorkflow,
  type ProjectField,
  refusedField,
  suggestKeyPrefix,
  useProjectCommand,
} from "./project-data";

function CreateProjectForm({
  workflows,
  onCreated,
}: {
  workflows: Workflow_Serialize[];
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
  const [submitting, setSubmitting] = useState(false);

  const live = workflows.filter((candidate) => !candidate.tombstone);
  const items = live.map((candidate) => ({ value: candidate.id, label: candidate.name }));

  async function submit(event: FormEvent) {
    event.preventDefault();
    setErrors({});
    setFormError(null);
    setSubmitting(true);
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
      const at = failure instanceof CoreError ? refusedField(failure) : null;
      const message = failure instanceof Error ? failure.message : String(failure);
      if (at) setErrors({ [at]: message });
      else setFormError(message);
    } finally {
      setSubmitting(false);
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
                if (!keyEdited) setKey(suggestKeyPrefix(event.target.value));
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
              }}
              value={key}
            />
          </FormField>
          <FormField error={errors.workflow} label="Workflow">
            <Select
              disabled={items.length === 0}
              items={items}
              onValueChange={(next) => {
                if (next !== null) setWorkflow(next);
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
          {formError ? (
            <p className="text-destructive-foreground text-sm" role="alert">
              {formError}
            </p>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
        <Button disabled={submitting} type="submit">
          Create project
        </Button>
      </DialogFooter>
    </Form>
  );
}

function DialogBody({ onCreated }: { onCreated: (projectId: string | null) => void }) {
  const workflows = useCoreQuery({ type: "list_workflows" }, "workflows");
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
  if (workflows.isPending) {
    return (
      <DialogPanel>
        <div aria-label="Loading the form" className="flex flex-col gap-3" role="status">
          <Skeleton className="h-9 w-full" />
          <Skeleton className="h-9 w-full" />
          <Skeleton className="h-9 w-full" />
        </div>
      </DialogPanel>
    );
  }
  return <CreateProjectForm onCreated={onCreated} workflows={workflows.data} />;
}

/**
 * The "New project" dialog: a name, a key prefix that follows the name until it is edited, and
 * the workflow, which starts as the one the core gives a project without one (the oldest live
 * workflow). The core's refusals are shown at the input they are about; `onCreated` gets the ID
 * of the new project once the project list includes it.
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
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogPopup>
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
        />
      </DialogPopup>
    </Dialog>
  );
}
