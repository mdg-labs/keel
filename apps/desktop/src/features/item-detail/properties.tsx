import { CalendarCheckIcon, CalendarPlusIcon } from "lucide-react";
import { type ComponentProps, Fragment, type ReactNode, useId, useState } from "react";
import { AvatarStack, ChipButton, PriorityMark, StatusMark } from "@/components/marks";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { AssigneesEditor, personName } from "@/features/items/editors/assignees";
import { DateText } from "@/features/items/date-text";
import { DateEditor, toLocalDate } from "@/features/items/editors/date";
import { PriorityEditor } from "@/features/items/editors/priority";
import { StatusEditor } from "@/features/items/editors/status";
import type {
  Command_Deserialize,
  ItemDetail_Serialize,
  LocalDate,
  NodeId,
  PersonId,
  Person_Serialize,
  Priority,
  StatusCategory,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { formatRelativeDate } from "@/lib/relative-date";
import { cn } from "@/lib/utils";
import { PanelSection } from "./panel-section";
import { NoValue, PropertyList, PropertyRow, ValueButton } from "./property-row";
import type { EditField, EditKey } from "./use-item-edits";

const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

const PRIORITIES: Record<Priority, string> = {
  low: "Low",
  medium: "Medium",
  high: "High",
  urgent: "Urgent",
};

/** The built-in properties, in the order of the panel's chips and of the page's rows. */
const PROPERTIES = ["status", "priority", "assignees", "start_date", "due_date"] as const satisfies readonly EditField[];
type PropertyField = (typeof PROPERTIES)[number];

const LABELS: Record<PropertyField, string> = {
  status: "Status",
  priority: "Priority",
  assignees: "Assignees",
  start_date: "Start date",
  due_date: "Due date",
};

/** How a property is drawn: a chip of the panel's row, or the value of a property row of the page. */
type Face = "chip" | "row";

const FIT: Record<Face, string> = {
  chip: "min-w-0 max-w-56 aria-invalid:border-destructive/64",
  row: "min-w-0 aria-invalid:border-destructive/36",
};

/** What a property with no value reads: its name in a chip, "None" beside its label in a row. */
function Unset({ face, property }: { face: Face; property: string }) {
  if (face === "row") return <NoValue />;
  return <span className="min-w-0 truncate text-muted-foreground">{property}</span>;
}

/** The button an editor opens from, in the shape of the face; it takes what the editor gives its trigger. */
function Trigger({
  face,
  icon,
  overdue,
  className,
  children,
  ...props
}: ComponentProps<"button"> & { face: Face; icon?: ReactNode; overdue?: boolean }) {
  if (face === "chip") {
    return (
      <ChipButton {...props} className={cn(FIT.chip, className)} icon={icon} overdue={overdue}>
        {children}
      </ChipButton>
    );
  }
  return (
    <ValueButton {...props} className={cn(FIT.row, overdue && "text-overdue", className)}>
      {icon}
      {children}
    </ValueButton>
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

/** Whether a due date is before `today` in a status that is not done: the due date of finished work is not late. */
function isOverdue(
  due: LocalDate | null,
  category: StatusCategory | undefined,
  today: LocalDate,
): boolean {
  return due !== null && category !== "done" && due < today;
}

/** What marks a property as invalid while the core's refusal of its last edit is on show. */
type Invalid = { "aria-invalid"?: true; "aria-describedby"?: string };

function AssigneesControl({
  face,
  assignees,
  people,
  invalid,
  onChange,
}: {
  face: Face;
  assignees: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  invalid: Invalid;
  onChange: (persons: PersonId[]) => void;
}) {
  const readOnly = useReadOnly();
  const [open, setOpen] = useState(false);
  const names = assignees.map((id) => personName(people.get(id)));
  const avatars = (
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
  );
  return (
    <Popover onOpenChange={setOpen} open={open && !readOnly}>
      <PopoverTrigger
        disabled={readOnly}
        render={
          <Trigger
            {...invalid}
            aria-label={`Assignees${names.length > 0 ? `: ${names.join(", ")}` : ""}`}
            disabled={readOnly}
            face={face}
            // A row with nobody reads "None" alone; the chip keeps the empty avatar.
            icon={face === "chip" || names.length > 0 ? avatars : undefined}
          />
        }
      >
        {names.length > 0 ? (
          <span className="min-w-0 truncate">{names.length > 1 ? `${names.length} people` : names[0]}</span>
        ) : (
          <Unset face={face} property="Assignees" />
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

/** A date property that opens the calendar; its name carries the day it shows. */
function DateControl({
  face,
  property,
  icon,
  date,
  today,
  overdue,
  invalid,
  onChange,
}: {
  face: Face;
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
        <Trigger
          {...invalid}
          aria-label={date === null ? property : `${property}: ${formatRelativeDate(date, today)}`}
          face={face}
          // The row's label says what the date is; the chip says it with its icon.
          icon={face === "chip" ? icon : undefined}
          overdue={overdue}
        >
          {date === null ? (
            <Unset face={face} property={property} />
          ) : (
            <DateText className="truncate" date={date} today={today} />
          )}
        </Trigger>
      }
      value={date}
    />
  );
}

/** What the built-in properties of an item are edited with. */
export type PropertyEdits = {
  status: (status: string) => void;
  priority: (priority: ItemDetail_Serialize["node"]["priority"]) => void;
  startDate: (date: string | null) => void;
  dueDate: (date: string | null) => void;
  assignees: (persons: PersonId[]) => void;
};

/** The edits of the item `id`, each as its command, run through the `run` of `useItemEdits`. */
export function propertyEdits(
  id: NodeId,
  run: (field: EditKey, edit: Command_Deserialize) => Promise<boolean>,
): PropertyEdits {
  return {
    status: (status) => void run("status", { type: "set_status", id, status }),
    priority: (priority) =>
      void run("priority", {
        type: "update_item",
        id,
        priority: priority === null ? { type: "clear" } : { type: "set", value: priority },
      }),
    startDate: (date) =>
      void run("start_date", {
        type: "update_item",
        id,
        start_date: date === null ? { type: "clear" } : { type: "set", value: date },
      }),
    dueDate: (date) =>
      void run("due_date", {
        type: "update_item",
        id,
        due_date: date === null ? { type: "clear" } : { type: "set", value: date },
      }),
    assignees: (persons) => void run("assignees", { type: "set_assignees", id, persons }),
  };
}

type PropertiesProps = {
  detail: ItemDetail_Serialize;
  workflow: Workflow_Serialize | null;
  statuses: readonly Status_Serialize[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  errors: Partial<Record<EditField, string>>;
  onEdit: PropertyEdits;
  /** The day dates are shown relative to and overdue is judged on; the current local day by default. */
  today?: LocalDate;
};

/** The control of each built-in property in the shape of `face`, marked while its edit is refused. */
function propertyControls(
  face: Face,
  { detail, workflow, statuses, people, onEdit, today }: PropertiesProps & { today: LocalDate },
  readOnly: boolean,
  invalid: (field: PropertyField) => Invalid,
): Record<PropertyField, ReactNode> {
  const { node, shown_status } = detail;
  const status = statuses.find((candidate) => candidate.id === shown_status);
  return {
    status: (
      <StatusEditor
        onChange={onEdit.status}
        statuses={statuses}
        transitions={workflow?.transitions ?? null}
        trigger={
          <Trigger
            {...invalid("status")}
            aria-label="Status"
            disabled={readOnly}
            face={face}
            icon={
              status ? (
                <StatusMark category={status.category} color={status.color} label={status.name} />
              ) : undefined
            }
          >
            {status ? (
              <span className="min-w-0 truncate">{status.name}</span>
            ) : (
              <Unset face={face} property="Status" />
            )}
          </Trigger>
        }
        value={shown_status}
      />
    ),
    priority: (
      <PriorityEditor
        onChange={onEdit.priority}
        trigger={
          <Trigger
            {...invalid("priority")}
            aria-label="Priority"
            disabled={readOnly}
            face={face}
            icon={face === "chip" || node.priority ? <PriorityMark priority={node.priority} /> : undefined}
          >
            {node.priority ? (
              <span className="min-w-0 truncate">{PRIORITIES[node.priority]}</span>
            ) : (
              <Unset face={face} property="Priority" />
            )}
          </Trigger>
        }
        value={node.priority}
      />
    ),
    assignees: (
      <AssigneesControl
        assignees={node.assignees}
        face={face}
        invalid={invalid("assignees")}
        onChange={onEdit.assignees}
        people={people}
      />
    ),
    start_date: (
      <DateControl
        date={node.start_date}
        face={face}
        icon={<CalendarPlusIcon />}
        invalid={invalid("start_date")}
        onChange={onEdit.startDate}
        property="Start date"
        today={today}
      />
    ),
    due_date: (
      <DateControl
        date={node.due_date}
        face={face}
        icon={<CalendarCheckIcon />}
        invalid={invalid("due_date")}
        onChange={onEdit.dueDate}
        overdue={isOverdue(node.due_date, status?.category, today)}
        property="Due date"
        today={today}
      />
    ),
  };
}

/**
 * The key properties of an item as one row of chips under its title, each opening its editor: the
 * status, the priority, the assignees and both dates. An unset one reads as its name. The core's
 * refusal of an edit is shown under the row and marks its chip.
 */
export function ItemChips(props: PropertiesProps) {
  const { errors } = props;
  const today = props.today ?? toLocalDate(new Date());
  const readOnly = useReadOnly();
  const id = useId();
  const controls = propertyControls("chip", { ...props, today }, readOnly, (field) =>
    errors[field] ? { "aria-invalid": true, "aria-describedby": `${id}-${field}` } : {},
  );
  return (
    <div className="flex flex-col gap-1" data-slot="item-detail-properties">
      <div aria-label="Properties" className="flex flex-wrap items-center gap-x-1.5 gap-y-2" role="group">
        {PROPERTIES.map((field) => (
          <Fragment key={field}>{controls[field]}</Fragment>
        ))}
      </div>
      {PROPERTIES.map((field) =>
        errors[field] ? (
          <p className="text-destructive-foreground text-xs" id={`${id}-${field}`} key={field} role="alert">
            {errors[field]}
          </p>
        ) : null,
      )}
    </div>
  );
}

/** The same properties as property rows, for the item's page: the refusal of an edit is under its row. */
export function ItemPropertyRows(props: PropertiesProps) {
  const { errors } = props;
  const today = props.today ?? toLocalDate(new Date());
  const readOnly = useReadOnly();
  const controls = propertyControls("row", { ...props, today }, readOnly, (field) =>
    errors[field] ? { "aria-invalid": true } : {},
  );
  return (
    <PropertyList>
      {PROPERTIES.map((field) => (
        <PropertyRow error={errors[field]} key={field} label={LABELS[field]}>
          {controls[field]}
        </PropertyRow>
      ))}
    </PropertyList>
  );
}

/** Who created the item and who last changed it, on one line where there is room for it. */
export function ItemStamps({
  detail,
  people,
}: {
  detail: ItemDetail_Serialize;
  people: ReadonlyMap<PersonId, Person_Serialize>;
}) {
  const { audit } = detail.node;
  return (
    <div className="flex flex-wrap gap-x-4 pt-2" data-slot="item-detail-stamps">
      <Stamp at={audit.created_at} by={audit.created_by} label="Created" people={people} />
      <Stamp at={audit.updated_at} by={audit.updated_by} label="Updated" people={people} />
    </div>
  );
}

/**
 * The "Fields" section: `children` (the property rows of the custom fields), then who created and
 * last changed the item.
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
  return (
    <PanelSection title="Fields">
      {children}
      <ItemStamps detail={detail} people={people} />
    </PanelSection>
  );
}
