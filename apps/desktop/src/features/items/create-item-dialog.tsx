import { useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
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
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import { ErrorState } from "@/features/shell/states";
import type {
  Command_Deserialize,
  FieldDef_Serialize,
  JsonValue,
  Node_Serialize,
  NodeId,
  PersonId,
  Priority,
  Query_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask, CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";
import {
  allowedParents,
  defaultParent,
  ITEM_KINDS,
  type ItemKind,
  noParentMessage,
  parentKindsToRead,
} from "./allowed-parents";
import { AssigneesEditor } from "./editors/assignees";
import { DateEditor } from "./editors/date";
import { PriorityEditor } from "./editors/priority";
import { StatusEditor } from "./editors/status";
import { RequiredFieldInput } from "./required-field-input";
import {
  type FieldInput,
  isMissing,
  refusedField,
  requiredOf,
  startingInput,
} from "./required-fields";

/** The most parents the dialog lists; the core's largest page. */
const PARENT_LIMIT = 1000;

/** The status a new item starts in, as the core picks it: the first live `todo` status. */
function initialStatus(statuses: readonly Status_Serialize[]): StatusId | null {
  return statuses.find((status) => status.category === "todo")?.id ?? null;
}

/** The epics or tasks of a project that an item of `kind` can go under. */
function useParentCandidates(projectId: NodeId, kind: ItemKind) {
  const kinds = parentKindsToRead(kind);
  const question: Query_Deserialize = {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [projectId] } },
        { type: "predicate", value: { type: "kind", kinds } },
      ],
    },
    page: { limit: PARENT_LIMIT, offset: 0 },
  };
  const candidates = useQuery({
    queryKey: coreQueryKey(question),
    queryFn: () => ask(question, "items"),
    enabled: kinds.length > 0,
  });
  return {
    isPending: kinds.length > 0 && candidates.isPending,
    error: candidates.error as CoreError | null,
    refetch: () => void candidates.refetch(),
    nodes: candidates.data?.rows.map((row) => row.node) ?? [],
    truncated: (candidates.data?.total ?? 0) > (candidates.data?.rows.length ?? 0),
  };
}

function FormField({
  label,
  error,
  description,
  children,
}: {
  label: string;
  error?: string | undefined;
  description?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Field>
      <FieldLabel>{label}</FieldLabel>
      {children}
      {description ? <FieldDescription>{description}</FieldDescription> : null}
      <FieldError match={error !== undefined}>{error}</FieldError>
    </Field>
  );
}

function LoadingForm() {
  return (
    <DialogPanel>
      <div aria-label="Loading the form" className="flex flex-col gap-3" role="status">
        <Skeleton className="h-9 w-full" />
        <Skeleton className="h-9 w-full" />
        <Skeleton className="h-9 w-full" />
        <Skeleton className="h-9 w-full" />
      </div>
    </DialogPanel>
  );
}

function ParentField({
  kind,
  candidates,
  parents,
  value,
  error,
  onChange,
}: {
  kind: ItemKind;
  candidates: ReturnType<typeof useParentCandidates>;
  parents: readonly Node_Serialize[];
  value: string | null;
  error: string | undefined;
  onChange: (parent: string) => void;
}) {
  let body: ReactNode;
  if (candidates.isPending) {
    body = (
      <p className="flex items-center gap-2 text-muted-foreground text-sm">
        <Spinner aria-label="Loading parents" />
        Loading parents&hellip;
      </p>
    );
  } else if (candidates.error) {
    body = (
      <ErrorState
        error={candidates.error}
        onRetry={candidates.refetch}
        title="The parents could not be loaded"
      />
    );
  } else if (parents.length === 0) {
    body = <p className="text-muted-foreground text-sm">{noParentMessage(kind)}</p>;
  } else {
    const items = parents.map((parent) => ({
      value: parent.id,
      label: `${parent.key} ${parent.title}`,
    }));
    body = (
      <Select
        items={items}
        onValueChange={(next) => {
          if (next !== null) onChange(next);
        }}
        value={value}
      >
        <SelectTrigger aria-invalid={error !== undefined} aria-label="Parent">
          <SelectValue placeholder="Choose a parent" />
        </SelectTrigger>
        <SelectPopup>
          {items.map((item) => (
            <SelectItem key={item.value} value={item.value}>
              {item.label}
            </SelectItem>
          ))}
        </SelectPopup>
      </Select>
    );
  }
  return (
    <FormField
      description={
        candidates.truncated
          ? `Only the first ${PARENT_LIMIT.toLocaleString()} are listed.`
          : undefined
      }
      error={error}
      label="Parent"
    >
      {body}
    </FormField>
  );
}

function CreateItemForm({
  project,
  required,
  lookups,
  initialTitle,
  presetStatus,
  presetKind,
  presetParent,
  onCreated,
}: {
  project: Node_Serialize;
  required: FieldDef_Serialize[];
  lookups: ReturnType<typeof useDetailLookups>;
  initialTitle: string;
  presetStatus: StatusId | undefined;
  presetKind: ItemKind | undefined;
  presetParent: NodeId | undefined;
  onCreated: () => void;
}) {
  const command = useCoreCommand();
  const [kind, setKind] = useState<ItemKind>(presetKind ?? "task");
  const [chosenParent, setChosenParent] = useState<string | null>(presetParent ?? null);
  const [title, setTitle] = useState(initialTitle);
  const [status, setStatus] = useState<StatusId | null>(
    () =>
      lookups.statuses.find((candidate) => candidate.id === presetStatus)?.id ??
      initialStatus(lookups.statuses),
  );
  const [priority, setPriority] = useState<Priority | null>(null);
  const [assignees, setAssignees] = useState<PersonId[]>([]);
  const [startDate, setStartDate] = useState<string | null>(null);
  const [dueDate, setDueDate] = useState<string | null>(null);
  const [values, setValues] = useState<Record<string, FieldInput>>(() =>
    Object.fromEntries(required.map((field) => [field.id, startingInput(field)])),
  );
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const candidates = useParentCandidates(project.id, kind);
  const parents = allowedParents(kind, project, candidates.nodes);
  // A preset parent that is not offered (still loading, or beyond the listed ones) is no parent:
  // the form asks for one rather than creating the item somewhere else.
  const parent = parents.some((candidate) => candidate.id === chosenParent)
    ? chosenParent
    : chosenParent !== null && chosenParent === presetParent
      ? null
      : defaultParent(kind, project, parents);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const missing: Record<string, string> = {};
    if (title.trim() === "") missing.title = "Enter a title.";
    if (parent === null) missing.parent = "Choose a parent.";
    for (const field of required) {
      if (isMissing(values[field.id])) missing[field.id] = `${field.name} is required.`;
    }
    setErrors(missing);
    setFormError(null);
    if (Object.keys(missing).length > 0 || parent === null) return;

    const fields: Record<string, JsonValue> = {};
    for (const field of required) fields[field.id] = values[field.id] ?? null;
    const create: Command_Deserialize = {
      type: "create_item",
      kind,
      parent,
      title: title.trim(),
      ...(status !== null ? { status } : {}),
      ...(priority !== null ? { priority } : {}),
      ...(assignees.length > 0 ? { assignees } : {}),
      ...(startDate !== null ? { start_date: startDate } : {}),
      ...(dueDate !== null ? { due_date: dueDate } : {}),
      ...(required.length > 0 ? { fields } : {}),
    };
    try {
      await command.mutateAsync(create);
      onCreated();
    } catch (failure) {
      const message = failure instanceof CoreError ? failure.message : String(failure);
      const at =
        failure instanceof CoreError && failure.error?.kind === "validation"
          ? refusedField(
              message,
              required.map((field) => field.id),
            )
          : null;
      if (at) setErrors({ [at]: message });
      else setFormError(message);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField label="Title" error={errors.title}>
            <Input
              aria-invalid={errors.title !== undefined || undefined}
              aria-label="Title"
              autoFocus
              onChange={(event) => setTitle(event.target.value)}
              value={title}
            />
          </FormField>
          <div className="grid grid-cols-2 gap-4">
            <FormField label="Kind">
              <Select
                items={ITEM_KINDS}
                onValueChange={(next) => {
                  if (next === null) return;
                  setKind(next as ItemKind);
                  setChosenParent(null);
                }}
                value={kind}
              >
                <SelectTrigger aria-label="Kind">
                  <SelectValue />
                </SelectTrigger>
                <SelectPopup>
                  {ITEM_KINDS.map((item) => (
                    <SelectItem key={item.value} value={item.value}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            </FormField>
            <ParentField
              candidates={candidates}
              error={errors.parent}
              kind={kind}
              onChange={setChosenParent}
              parents={parents}
              value={parent}
            />
          </div>
          <div className="grid grid-cols-2 gap-4">
            <FormField label="Status">
              <StatusEditor
                onChange={setStatus}
                statuses={lookups.statuses}
                transitions={null}
                value={status}
              />
            </FormField>
            <FormField label="Priority">
              <PriorityEditor onChange={setPriority} value={priority} />
            </FormField>
          </div>
          <FormField label="Assignees">
            <AssigneesEditor onChange={setAssignees} people={lookups.people} value={assignees} />
          </FormField>
          <div className="grid grid-cols-2 gap-4">
            <FormField label="Start date">
              <DateEditor label="Start date" onChange={setStartDate} value={startDate} />
            </FormField>
            <FormField label="Due date">
              <DateEditor label="Due date" onChange={setDueDate} value={dueDate} />
            </FormField>
          </div>
          {required.map((field) => (
            <FormField error={errors[field.id]} key={field.id} label={field.name}>
              <RequiredFieldInput
                field={field}
                invalid={errors[field.id] !== undefined}
                onChange={(next) => setValues((previous) => ({ ...previous, [field.id]: next }))}
                people={lookups.people}
                value={values[field.id] ?? null}
              />
            </FormField>
          ))}
          {formError ? (
            <p className="text-destructive-foreground text-sm" role="alert">
              {formError}
            </p>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
        <Button disabled={command.isPending} type="submit">
          Create item
        </Button>
      </DialogFooter>
    </Form>
  );
}

function DialogBody({
  projectId,
  initialTitle,
  presetStatus,
  presetKind,
  presetParent,
  onCreated,
}: {
  projectId: NodeId;
  initialTitle: string;
  presetStatus: StatusId | undefined;
  presetKind: ItemKind | undefined;
  presetParent: NodeId | undefined;
  onCreated: () => void;
}) {
  const lookups = useDetailLookups(projectId);
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const fields = useCoreQuery({ type: "list_fields", project: projectId }, "fields");

  const error = lookups.error ?? project.error ?? fields.error;
  if (error) {
    return (
      <DialogPanel>
        <ErrorState
          error={error}
          onRetry={() => {
            lookups.refetch();
            if (project.isError) void project.refetch();
            if (fields.isError) void fields.refetch();
          }}
          title="The form could not be loaded"
        />
      </DialogPanel>
    );
  }
  if (lookups.isPending || project.isPending || fields.data === undefined) return <LoadingForm />;
  if (!project.data) {
    return (
      <DialogPanel>
        <ErrorState error={{ message: "This project no longer exists." }} title="The form could not be loaded" />
      </DialogPanel>
    );
  }
  return (
    <CreateItemForm
      initialTitle={initialTitle}
      lookups={lookups}
      onCreated={onCreated}
      presetKind={presetKind}
      presetParent={presetParent}
      presetStatus={presetStatus}
      project={project.data}
      required={requiredOf(fields.data)}
    />
  );
}

/**
 * The "New item" dialog of a project: kind, parent (only those the hierarchy allows for the kind),
 * title, status, priority, assignees, dates and an input for each required custom field. A
 * required field left empty blocks the submit; a refusal of the core is shown at the field it is
 * about. `initialTitle` is what a quick add carried over, and `initialStatus` the status it starts
 * in instead of the workflow's initial one (ignored when the project's workflow has no such live
 * status). `initialKind` and `initialParent` start the form on that kind and parent, as "Add child"
 * of an item does.
 */
export function CreateItemDialog({
  projectId,
  open,
  onOpenChange,
  initialTitle = "",
  initialStatus: presetStatus,
  initialKind,
  initialParent,
}: {
  projectId: NodeId;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialTitle?: string;
  initialStatus?: StatusId;
  initialKind?: ItemKind;
  initialParent?: NodeId;
}) {
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>New item</DialogTitle>
          <DialogDescription>Add an epic, task or subtask to this project.</DialogDescription>
        </DialogHeader>
        <DialogBody
          initialTitle={initialTitle}
          onCreated={() => onOpenChange(false)}
          presetKind={initialKind}
          presetParent={initialParent}
          presetStatus={presetStatus}
          projectId={projectId}
        />
      </DialogPopup>
    </Dialog>
  );
}
