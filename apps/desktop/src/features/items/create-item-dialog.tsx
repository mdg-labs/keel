import { useQuery } from "@tanstack/react-query";
import { CalendarCheck, CalendarPlus } from "lucide-react";
import { type FormEvent, type ReactNode, type RefObject, useId, useRef, useState } from "react";
import { Chip, KindIcon, PriorityMark, StatusMark } from "@/components/marks";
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
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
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
  Person_Serialize,
  Priority,
  Query_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask, CoreError, isOutcomeUnknown } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";
import { cn } from "@/lib/utils";
import {
  allowedParents,
  defaultParent,
  ITEM_KINDS,
  type ItemKind,
  noParentMessage,
  parentKindsToRead,
} from "./allowed-parents";
import { AssigneesChip, type Choice, ChoiceChip, DateChip } from "./create-item-chips";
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

/** `ids` without the people who are deleted or not people of the workspace. */
function livePeople(
  ids: readonly PersonId[],
  people: ReadonlyMap<PersonId, Person_Serialize>,
): PersonId[] {
  return ids.filter((id) => {
    const person = people.get(id);
    return person !== undefined && !person.tombstone;
  });
}

/** The epics or tasks of a project that an item of `kind` can go under, read once `enabled`. */
function useParentCandidates(projectId: NodeId, kind: ItemKind, enabled: boolean) {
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
    enabled: enabled && kinds.length > 0,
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
  labelClassName,
  children,
}: {
  label: string;
  error?: string | undefined;
  labelClassName?: string;
  children: ReactNode;
}) {
  return (
    <Field>
      <FieldLabel className={labelClassName}>{label}</FieldLabel>
      {children}
      <FieldError match={error !== undefined}>{error}</FieldError>
    </Field>
  );
}

/** The chips of the row, as placeholders of about their width. */
const CHIP_SKELETONS = [
  { name: "kind", width: "w-16" },
  { name: "parent", width: "w-28" },
  { name: "status", width: "w-20" },
  { name: "priority", width: "w-20" },
  { name: "assignees", width: "w-24" },
  { name: "start", width: "w-24" },
  { name: "due", width: "w-24" },
];

/** The row of chips while the form loads; the title above it is already the real field. */
function LoadingChips() {
  return (
    <div
      aria-label="Loading the form"
      className="flex flex-wrap gap-x-1.5 gap-y-2"
      role="status"
    >
      {CHIP_SKELETONS.map((chip) => (
        <Skeleton className={cn("h-5.5 rounded-control", chip.width)} key={chip.name} />
      ))}
    </div>
  );
}

const KIND_CHOICES: Choice[] = ITEM_KINDS.map((item) => ({
  value: item.value,
  label: item.label,
  mark: <KindIcon kind={item.value} />,
}));

const NO_PRIORITY = "none";

const PRIORITY_CHOICES: Choice[] = [
  { value: NO_PRIORITY, label: "No priority", mark: <PriorityMark priority={null} /> },
  { value: "low", label: "Low", mark: <PriorityMark priority="low" /> },
  { value: "medium", label: "Medium", mark: <PriorityMark priority="medium" /> },
  { value: "high", label: "High", mark: <PriorityMark priority="high" /> },
  { value: "urgent", label: "Urgent", mark: <PriorityMark priority="urgent" /> },
];

/** The chip of the parent, while the candidates load or once they are there; none otherwise. */
function ParentChip({
  candidates,
  parents,
  value,
  invalid,
  describedBy,
  onChange,
}: {
  candidates: ReturnType<typeof useParentCandidates>;
  parents: readonly Node_Serialize[];
  value: string | null;
  invalid: boolean;
  describedBy: string | undefined;
  onChange: (parent: string) => void;
}) {
  if (candidates.isPending) {
    return (
      <Chip icon={<Spinner aria-label="Loading parents" />}>Loading parents&hellip;</Chip>
    );
  }
  if (candidates.error || parents.length === 0) return null;
  return (
    <ChoiceChip
      choices={parents.map((parent) => ({
        value: parent.id,
        label: `${parent.key} ${parent.title}`,
      }))}
      describedBy={describedBy}
      invalid={invalid}
      onChange={onChange}
      property="Parent"
      value={value}
    />
  );
}

/** What the parent chip cannot say: why the parents could not be read, or why there is none. */
function ParentNotice({
  kind,
  candidates,
  parents,
}: {
  kind: ItemKind;
  candidates: ReturnType<typeof useParentCandidates>;
  parents: readonly Node_Serialize[];
}) {
  if (candidates.isPending) return null;
  if (candidates.error) {
    return (
      <ErrorState
        error={candidates.error}
        onRetry={candidates.refetch}
        title="The parents could not be loaded"
      />
    );
  }
  if (parents.length === 0) {
    return <p className="text-muted-foreground text-sm">{noParentMessage(kind)}</p>;
  }
  if (candidates.truncated) {
    return (
      <p className="text-muted-foreground text-xs">
        Only the first {PARENT_LIMIT.toLocaleString()} are listed.
      </p>
    );
  }
  return null;
}

/**
 * The form. Its title field is there from the first render, so what is typed while the rest loads
 * stays in it; the chips and the required fields follow once `project` is read. The state below
 * holds only what the person chose, and what depends on the loaded data is derived from it.
 */
function CreateItemForm({
  projectId,
  project,
  required,
  lookups,
  title,
  setTitle,
  titleRef,
  focusTitle,
  presetStatus,
  presetKind,
  presetParent,
  presetPriority,
  presetAssignees,
  refreshError,
  onRetry,
  pending,
  setPending,
  onCreated,
}: {
  projectId: NodeId;
  /** The project, once the form is loaded; `null` while it loads. */
  project: Node_Serialize | null;
  required: FieldDef_Serialize[];
  lookups: ReturnType<typeof useDetailLookups>;
  title: string;
  setTitle: (title: string) => void;
  titleRef: RefObject<HTMLInputElement | null>;
  /** Whether the title takes the focus as the form appears; the dialog sees to it when it opens. */
  focusTitle: boolean;
  presetStatus: StatusId | undefined;
  presetKind: ItemKind | undefined;
  presetParent: NodeId | undefined;
  presetPriority: Priority | undefined;
  presetAssignees: readonly PersonId[] | undefined;
  refreshError: CoreError | null;
  onRetry: () => void;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onCreated: () => void;
}) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [kind, setKind] = useState<ItemKind>(presetKind ?? "task");
  const [chosenParent, setChosenParent] = useState<string | null>(presetParent ?? null);
  const [chosenStatus, setStatus] = useState<StatusId | null>(presetStatus ?? null);
  const [priority, setPriority] = useState<Priority | null>(presetPriority ?? null);
  const [chosenAssignees, setAssignees] = useState<PersonId[]>(() => [...(presetAssignees ?? [])]);
  const [startDate, setStartDate] = useState<string | null>(null);
  const [dueDate, setDueDate] = useState<string | null>(null);
  const [typed, setValues] = useState<Record<string, FieldInput>>({});
  const values = Object.fromEntries(
    required.map((field) => [
      field.id,
      field.id in typed ? (typed[field.id] ?? null) : startingInput(field),
    ]),
  );
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const candidates = useParentCandidates(projectId, kind, project !== null);
  const parents = project === null ? [] : allowedParents(kind, project, candidates.nodes);
  // The default parent applies only while nothing is chosen. A chosen or preset parent that is not
  // offered (still loading, beyond the listed ones, or gone since it was picked) is no parent: the
  // form asks for one rather than creating the item somewhere else.
  const parent =
    project === null
      ? null
      : chosenParent === null
        ? defaultParent(kind, project, parents)
        : parents.some((candidate) => candidate.id === chosenParent)
        ? chosenParent
        : null;
  // A chosen status that the workflow no longer has falls back to the workflow's initial one, and
  // a chosen person who was deleted is no assignee.
  const status = lookups.statuses.some((candidate) => candidate.id === chosenStatus)
    ? chosenStatus
    : initialStatus(lookups.statuses);
  const assignees = livePeople(chosenAssignees, lookups.people);

  /** Drops the error shown at `key`, once the field it is about is edited. */
  function clearError(key: string) {
    setErrors((previous) => {
      const next = { ...previous };
      delete next[key];
      return next;
    });
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (readOnly || project === null) return;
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
    setPending(true);
    try {
      await command.mutateAsync(create);
      onCreated();
    } catch (failure) {
      // The item may be there, so the form does not offer it again (`execute` says why).
      if (isOutcomeUnknown(failure)) {
        onCreated();
        return;
      }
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
    } finally {
      setPending(false);
    }
  }

  const statusChoices: Choice[] = lookups.statuses.map((candidate) => ({
    value: candidate.id,
    label: candidate.name,
    mark: <StatusMark category={candidate.category} color={candidate.color} label={candidate.name} />,
  }));
  const parentError = useId();

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={errors.title} label="Title" labelClassName="sr-only">
            <Input
              aria-invalid={errors.title !== undefined || undefined}
              aria-label="Title"
              autoFocus={focusTitle}
              className="-mx-2 flex w-[calc(100%+--spacing(4))] rounded-control font-semibold text-item-title has-focus-visible:ring-2 has-focus-visible:ring-ring **:data-[slot=input]:px-2"
              onChange={(event) => {
                setTitle(event.target.value);
                clearError("title");
              }}
              placeholder="Item title"
              ref={titleRef}
              unstyled
              value={title}
            />
          </FormField>
          {project === null ? <LoadingChips /> : null}
          {project !== null ? (
            <div className="flex flex-col gap-2">
              <div aria-label="Properties" className="flex flex-wrap items-center gap-x-1.5 gap-y-2" role="group">
                <ChoiceChip
                  choices={KIND_CHOICES}
                  onChange={(next) => {
                    setKind(next as ItemKind);
                    setChosenParent(null);
                    clearError("parent");
                  }}
                  property="Kind"
                  value={kind}
                />
                <ParentChip
                  candidates={candidates}
                  describedBy={errors.parent !== undefined ? parentError : undefined}
                  invalid={errors.parent !== undefined}
                  onChange={(next) => {
                    setChosenParent(next);
                    clearError("parent");
                  }}
                  parents={parents}
                  value={parent}
                />
                <ChoiceChip
                  choices={statusChoices}
                  onChange={setStatus}
                  property="Status"
                  value={status}
                />
                <ChoiceChip
                  choices={PRIORITY_CHOICES}
                  emptyMark={<PriorityMark priority={null} />}
                  emptyValue={NO_PRIORITY}
                  onChange={(next) => setPriority(next === NO_PRIORITY ? null : (next as Priority))}
                  property="Priority"
                  value={priority ?? NO_PRIORITY}
                />
                <AssigneesChip onChange={setAssignees} people={lookups.people} value={assignees} />
                <DateChip
                  icon={<CalendarPlus />}
                  onChange={setStartDate}
                  property="Start date"
                  value={startDate}
                />
                <DateChip
                  icon={<CalendarCheck />}
                  onChange={setDueDate}
                  property="Due date"
                  value={dueDate}
                />
              </div>
              {errors.parent !== undefined ? (
                <p className="text-destructive-foreground text-xs" id={parentError} role="alert">
                  {errors.parent}
                </p>
              ) : null}
              <ParentNotice candidates={candidates} kind={kind} parents={parents} />
            </div>
          ) : null}
          {required.map((field) => (
            <FormField error={errors[field.id]} key={field.id} label={field.name}>
              <RequiredFieldInput
                field={field}
                invalid={errors[field.id] !== undefined}
                onChange={(next) => {
                  setValues((previous) => ({ ...previous, [field.id]: next }));
                  clearError(field.id);
                }}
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
          {refreshError ? (
            <ErrorState
              error={refreshError}
              onRetry={onRetry}
              title="The form could not be refreshed"
            />
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button
          aria-busy={command.isPending}
          disabled={readOnly || project === null}
          loading={command.isPending}
          type="submit"
        >
          Create item
        </Button>
      </DialogFooter>
    </Form>
  );
}

/**
 * The form, with its title field from the start and the rest once what it is built from is loaded.
 * A refresh of that which failed keeps the form and what was typed in it, with the error beside it;
 * only a first load that failed replaces the form, and the title typed until then is kept for the
 * retry. The workflows and the people are asked here as `useDetailLookups` asks them, to know
 * whether they hold data.
 */
function DialogBody({
  projectId,
  titleRef,
  initialTitle,
  presetStatus,
  presetKind,
  presetParent,
  presetPriority,
  presetAssignees,
  pending,
  setPending,
  onCreated,
}: {
  projectId: NodeId;
  titleRef: RefObject<HTMLInputElement | null>;
  initialTitle: string;
  presetStatus: StatusId | undefined;
  presetKind: ItemKind | undefined;
  presetParent: NodeId | undefined;
  presetPriority: Priority | undefined;
  presetAssignees: readonly PersonId[] | undefined;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onCreated: () => void;
}) {
  const [title, setTitle] = useState(initialTitle);
  const [loadFailed, setLoadFailed] = useState(false);
  const lookups = useDetailLookups(projectId);
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const fields = useCoreQuery({ type: "list_fields", project: projectId }, "fields");
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");

  const error = lookups.error ?? project.error ?? fields.error;
  const retry = () => {
    lookups.refetch();
    if (project.isError) void project.refetch();
    if (fields.isError) void fields.refetch();
  };
  const loaded =
    project.data !== undefined &&
    fields.data !== undefined &&
    workflows.data !== undefined &&
    people.data !== undefined;
  if (error && !loaded) {
    // The form that returns after this takes the focus back. It must not on the opening itself:
    // the dialog reads what had the focus, to give it back, only after the form is there.
    if (!loadFailed) setLoadFailed(true);
    return (
      <DialogPanel>
        <ErrorState error={error} onRetry={retry} title="The form could not be loaded" />
      </DialogPanel>
    );
  }
  if (loaded && !project.data) {
    return (
      <DialogPanel>
        <ErrorState error={{ message: "This project no longer exists." }} title="The form could not be loaded" />
      </DialogPanel>
    );
  }
  return (
    <CreateItemForm
      focusTitle={loadFailed}
      lookups={lookups}
      onCreated={onCreated}
      onRetry={retry}
      pending={pending}
      presetKind={presetKind}
      presetAssignees={presetAssignees}
      presetParent={presetParent}
      presetPriority={presetPriority}
      presetStatus={presetStatus}
      project={loaded ? (project.data ?? null) : null}
      projectId={projectId}
      refreshError={error}
      required={fields.data ? requiredOf(fields.data) : []}
      setPending={setPending}
      setTitle={setTitle}
      title={title}
      titleRef={titleRef}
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
 * of an item does; `initialPriority` and `initialAssignees` start it on that priority and those
 * people (one who is not a live person of the workspace is left out), as a quick add in a group
 * does. The dialog cannot be dismissed while the item is being created.
 */
export function CreateItemDialog({
  projectId,
  open,
  onOpenChange,
  initialTitle = "",
  initialStatus: presetStatus,
  initialKind,
  initialParent,
  initialPriority,
  initialAssignees,
}: {
  projectId: NodeId;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialTitle?: string;
  initialStatus?: StatusId;
  initialKind?: ItemKind;
  initialParent?: NodeId;
  initialPriority?: Priority;
  initialAssignees?: readonly PersonId[];
}) {
  const dialog = usePendingDialog(onOpenChange);
  // The title field takes the focus when the dialog opens, so that the first keys go into it.
  const titleRef = useRef<HTMLInputElement>(null);
  return (
    <Dialog onOpenChange={dialog.onOpenChange} open={open}>
      <DialogPopup closeProps={{ disabled: dialog.pending }} initialFocus={titleRef}>
        <DialogHeader>
          <DialogTitle className="font-semibold text-title">New item</DialogTitle>
          <DialogDescription>Add an epic, task or subtask to this project.</DialogDescription>
        </DialogHeader>
        <DialogBody
          initialTitle={initialTitle}
          onCreated={() => onOpenChange(false)}
          pending={dialog.pending}
          presetKind={initialKind}
          presetAssignees={initialAssignees}
          presetParent={initialParent}
          presetPriority={initialPriority}
          presetStatus={presetStatus}
          projectId={projectId}
          setPending={dialog.setPending}
          titleRef={titleRef}
        />
      </DialogPopup>
    </Dialog>
  );
}
