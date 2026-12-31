import { CalendarCheckIcon, CalendarPlusIcon } from "lucide-react";
import { type ReactNode, useId, useState } from "react";
import { AvatarStack, ChipButton, PriorityMark, StatusMark } from "@/components/marks";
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
import { formatRelativeDate } from "@/lib/relative-date";
import { PanelSection } from "./panel-section";
import type { EditField } from "./use-item-edits";

const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

const PRIORITIES: Record<Priority, string> = {
  low: "Low",
  medium: "Medium",
  high: "High",
  urgent: "Urgent",
};

/** The properties that are chips, in the order of the row. */
const CHIPS = ["status", "priority", "assignees", "start_date", "due_date"] as const satisfies readonly EditField[];
type ChipField = (typeof CHIPS)[number];

const CHIP_FIT = "min-w-0 max-w-56 aria-invalid:border-destructive/64";

/** What a chip with no value reads: the property's name, muted. */
function Unset({ property }: { property: string }) {
  return <span className="min-w-0 truncate text-muted-foreground">{property}</span>;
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

/** Whether a due date is before `today` in a status that is not done: the due date of finished work is not late. */
function isOverdue(
  due: LocalDate | null,
  category: StatusCategory | undefined,
  today: LocalDate,
): boolean {
  return due !== null && category !== "done" && due < today;
}

/** What marks a chip as invalid while the core's refusal of its last edit is on show. */
type Invalid = { "aria-invalid"?: true; "aria-describedby"?: string };

function AssigneesChip({
  assignees,
  people,
  invalid,
  onChange,
}: {
  assignees: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  invalid: Invalid;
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
          <ChipButton
            {...invalid}
            aria-label={`Assignees${names.length > 0 ? `: ${names.join(", ")}` : ""}`}
            className={CHIP_FIT}
            disabled={readOnly}
            icon={
              <AvatarStack
                people={assignees.map((id) => {
                  const person = people.get(id);
                  return {
                    id,
                    name: personName(person),
                    initials: person && !person.tombstone ? undefined : "?",
                  };
                })}
              />
            }
          />
        }
      >
        {names.length > 0 ? (
          <span className="min-w-0 truncate">{names.length > 1 ? `${names.length} people` : names[0]}</span>
        ) : (
          <Unset property="Assignees" />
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

/** A date property as a chip that opens the calendar; its name carries the day it shows. */
function DateChip({
  property,
  icon,
  date,
  today,
  overdue,
  invalid,
  onChange,
}: {
  property: string;
  icon: ReactNode;
  date: LocalDate | null;
  today: LocalDate;
  overdue?: boolean;
  invalid: Invalid;
  onChange: (date: LocalDate | null) => void;
}) {
  return (
    <DateEditor
      label={property}
      onChange={onChange}
      trigger={
        <ChipButton
          {...invalid}
          aria-label={date === null ? property : `${property}: ${formatRelativeDate(date, today)}`}
          className={CHIP_FIT}
          icon={icon}
          overdue={overdue}
        >
          {date === null ? (
            <Unset property={property} />
          ) : (
            <DateText className="truncate" date={date} today={today} />
          )}
        </ChipButton>
      }
      value={date}
    />
  );
}

/**
 * The key properties of an item as one row of chips under its title, each opening its editor: the
 * status, the priority, the assignees and both dates. An unset one reads as its name. The core's
 * refusal of an edit is shown under the row and marks its chip.
 */
export function ItemChips({
  detail,
  workflow,
  statuses,
  people,
  errors,
  onEdit,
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
  /** The day dates are shown relative to and overdue is judged on; the current local day by default. */
  today?: LocalDate;
}) {
  const { node, shown_status } = detail;
  const today = reference ?? toLocalDate(new Date());
  const readOnly = useReadOnly();
  const status = statuses.find((candidate) => candidate.id === shown_status);
  const id = useId();
  const invalid = (field: ChipField): Invalid =>
    errors[field] ? { "aria-invalid": true, "aria-describedby": `${id}-${field}` } : {};
  return (
    <div className="flex flex-col gap-1" data-slot="item-detail-properties">
      <div aria-label="Properties" className="flex flex-wrap items-center gap-x-1.5 gap-y-2" role="group">
        <StatusEditor
          onChange={onEdit.status}
          statuses={statuses}
          transitions={workflow?.transitions ?? null}
          trigger={
            <ChipButton
              {...invalid("status")}
              aria-label="Status"
              className={CHIP_FIT}
              disabled={readOnly}
              icon={
                status ? (
                  <StatusMark category={status.category} color={status.color} label={status.name} />
                ) : undefined
              }
            >
              {status ? <span className="min-w-0 truncate">{status.name}</span> : <Unset property="Status" />}
            </ChipButton>
          }
          value={shown_status}
        />
        <PriorityEditor
          onChange={onEdit.priority}
          trigger={
            <ChipButton
              {...invalid("priority")}
              aria-label="Priority"
              className={CHIP_FIT}
              disabled={readOnly}
              icon={<PriorityMark priority={node.priority} />}
            >
              {node.priority ? (
                <span className="min-w-0 truncate">{PRIORITIES[node.priority]}</span>
              ) : (
                <Unset property="Priority" />
              )}
            </ChipButton>
          }
          value={node.priority}
        />
        <AssigneesChip
          assignees={node.assignees}
          invalid={invalid("assignees")}
          onChange={onEdit.assignees}
          people={people}
        />
        <DateChip
          date={node.start_date}
          icon={<CalendarPlusIcon />}
          invalid={invalid("start_date")}
          onChange={onEdit.startDate}
          property="Start date"
          today={today}
        />
        <DateChip
          date={node.due_date}
          icon={<CalendarCheckIcon />}
          invalid={invalid("due_date")}
          onChange={onEdit.dueDate}
          overdue={isOverdue(node.due_date, status?.category, today)}
          property="Due date"
          today={today}
        />
      </div>
      {CHIPS.map((field) =>
        errors[field] ? (
          <p className="text-destructive-foreground text-xs" id={`${id}-${field}`} key={field} role="alert">
            {errors[field]}
          </p>
        ) : null,
      )}
    </div>
  );
}

/**
 * The "Fields" section: `children` (the property rows of the custom fields), then who created and
 * last changed the item, on one line where there is room for it.
 */
export function ItemFieldsSection({
  detail,
  people,
  children,
}: {
  detail: ItemDetail_Serialize;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  children: ReactNode;
}) {
  const { audit } = detail.node;
  return (
    <PanelSection title="Fields">
      {children}
      <div className="flex flex-wrap gap-x-4 pt-2" data-slot="item-detail-stamps">
        <Stamp at={audit.created_at} by={audit.created_by} label="Created" people={people} />
        <Stamp at={audit.updated_at} by={audit.updated_by} label="Updated" people={people} />
      </div>
    </PanelSection>
  );
}
