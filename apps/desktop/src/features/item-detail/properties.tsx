import { type ReactNode, useState } from "react";
import { AvatarStack, PriorityMark, StatusMark } from "@/components/marks";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { AssigneesEditor, personName } from "@/features/items/editors/assignees";
import { DateText } from "@/features/items/date-text";
import { DateEditor, toLocalDate } from "@/features/items/editors/date";
import { PriorityEditor } from "@/features/items/editors/priority";
import { StatusEditor } from "@/features/items/editors/status";
import type {
  ItemDetail_Serialize,
  LocalDate,
  PersonId,
  Person_Serialize,
  Priority,
  StatusCategory,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { NoValue, PropertyList, PropertyRow, ValueButton } from "./property-row";
import type { EditField } from "./use-item-edits";

const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

const PRIORITIES: Record<Priority, string> = {
  low: "Low",
  medium: "Medium",
  high: "High",
  urgent: "Urgent",
};

/** The mark is decorative where the value's name is shown beside it, so it is not read twice. */
function Decorative({ children }: { children: ReactNode }) {
  return (
    <span aria-hidden className="inline-flex shrink-0">
      {children}
    </span>
  );
}

function Stamp({
  label,
  at,
  by,
  people,
}: {
  label: string;
  at: number;
  by: PersonId;
  people: ReadonlyMap<PersonId, Person_Serialize>;
}) {
  return (
    <p className="text-muted-foreground text-xs leading-4">
      {label} by {personName(people.get(by))} on{" "}
      <time dateTime={new Date(at).toISOString()}>{timeFormat.format(new Date(at))}</time>
    </p>
  );
}

/** A date property's value: the day relative to `today`, in the overdue colour when a due date is past and not done. */
function DateValue({
  date,
  today,
  overdue = false,
}: {
  date: LocalDate | null;
  today: LocalDate;
  overdue?: boolean;
}) {
  if (date === null) return <NoValue />;
  return <DateText className={cn(overdue && "text-overdue")} date={date} today={today} />;
}

/** Whether a due date is before `today` in a status that is not done: the due date of finished work is not late. */
function isOverdue(
  due: LocalDate | null,
  category: StatusCategory | undefined,
  today: LocalDate,
): boolean {
  return due !== null && category !== "done" && due < today;
}

function AssigneesValue({
  assignees,
  people,
  onChange,
}: {
  assignees: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onChange: (persons: PersonId[]) => void;
}) {
  const readOnly = useReadOnly();
  const [open, setOpen] = useState(false);
  const names = assignees.map((id) => personName(people.get(id)));
  return (
    <Popover onOpenChange={setOpen} open={open && !readOnly}>
      <PopoverTrigger
        disabled={readOnly}
        render={
          <ValueButton
            aria-label={`Assignees${names.length > 0 ? `: ${names.join(", ")}` : ""}`}
            disabled={readOnly}
          />
        }
      >
        {assignees.length > 0 ? (
          <AvatarStack
            people={assignees.map((id) => {
              const person = people.get(id);
              return {
                id,
                name: personName(person),
                initials: person && !person.tombstone ? undefined : "?",
              };
            })}
            size="large"
          />
        ) : (
          <NoValue />
        )}
      </PopoverTrigger>
      <PopoverPopup align="start">
        <div className="w-64">
          <AssigneesEditor
            onChange={(persons) => {
              setOpen(false);
              onChange(persons);
            }}
            people={people}
            startOpen
            value={assignees}
          />
        </div>
      </PopoverPopup>
    </Popover>
  );
}

/**
 * The properties of an item as one list of property rows: the built-in ones, then `fields` (the
 * custom fields, whose rows are the same), and who created and last changed the item at the end.
 */
export function ItemProperties({
  detail,
  workflow,
  statuses,
  people,
  errors,
  onEdit,
  fields,
  today: reference,
}: {
  detail: ItemDetail_Serialize;
  workflow: Workflow_Serialize | null;
  statuses: readonly Status_Serialize[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  errors: Partial<Record<EditField, string>>;
  onEdit: {
    status: (status: string) => void;
    priority: (priority: ItemDetail_Serialize["node"]["priority"]) => void;
    startDate: (date: string | null) => void;
    dueDate: (date: string | null) => void;
    assignees: (persons: PersonId[]) => void;
  };
  fields?: ReactNode;
  /** The day dates are shown relative to and overdue is judged on; the current local day by default. */
  today?: LocalDate;
}) {
  const { node, shown_status } = detail;
  const today = reference ?? toLocalDate(new Date());
  const readOnly = useReadOnly();
  const status = statuses.find((candidate) => candidate.id === shown_status);
  return (
    <div className="flex flex-col gap-1">
      <PropertyList>
        <PropertyRow error={errors.status} label="Status">
          <StatusEditor
            onChange={onEdit.status}
            statuses={statuses}
            transitions={workflow?.transitions ?? null}
            trigger={
              <ValueButton aria-label="Status" disabled={readOnly}>
                {status ? (
                  <>
                    <Decorative>
                      <StatusMark
                        category={status.category}
                        className="opacity-100"
                        color={status.color}
                        label={status.name}
                      />
                    </Decorative>
                    <span className="truncate">{status.name}</span>
                  </>
                ) : (
                  <NoValue />
                )}
              </ValueButton>
            }
            value={shown_status}
          />
        </PropertyRow>
        <PropertyRow error={errors.priority} label="Priority">
          <PriorityEditor
            onChange={onEdit.priority}
            trigger={
              <ValueButton aria-label="Priority" disabled={readOnly}>
                {node.priority ? (
                  <>
                    <Decorative>
                      <PriorityMark className="opacity-100" priority={node.priority} />
                    </Decorative>
                    <span className="truncate">{PRIORITIES[node.priority]}</span>
                  </>
                ) : (
                  <NoValue />
                )}
              </ValueButton>
            }
            value={node.priority}
          />
        </PropertyRow>
        <PropertyRow error={errors.start_date} label="Start date">
          <DateEditor
            label="Start date"
            onChange={onEdit.startDate}
            trigger={
              <ValueButton aria-label="Start date">
                <DateValue date={node.start_date} today={today} />
              </ValueButton>
            }
            value={node.start_date}
          />
        </PropertyRow>
        <PropertyRow error={errors.due_date} label="Due date">
          <DateEditor
            label="Due date"
            onChange={onEdit.dueDate}
            trigger={
              <ValueButton aria-label="Due date">
                <DateValue
                  date={node.due_date}
                  overdue={isOverdue(node.due_date, status?.category, today)}
                  today={today}
                />
              </ValueButton>
            }
            value={node.due_date}
          />
        </PropertyRow>
        <PropertyRow error={errors.assignees} label="Assignees">
          <AssigneesValue assignees={node.assignees} onChange={onEdit.assignees} people={people} />
        </PropertyRow>
      </PropertyList>
      {fields}
      <div className="mt-2 flex flex-col gap-1">
        <Stamp at={node.audit.created_at} by={node.audit.created_by} label="Created" people={people} />
        <Stamp at={node.audit.updated_at} by={node.audit.updated_by} label="Updated" people={people} />
      </div>
    </div>
  );
}
