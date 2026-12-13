import type { ReactNode } from "react";
import { AssigneesEditor, personName } from "@/features/items/editors/assignees";
import { DateEditor } from "@/features/items/editors/date";
import { PriorityEditor } from "@/features/items/editors/priority";
import { StatusEditor } from "@/features/items/editors/status";
import type {
  ItemDetail_Serialize,
  PersonId,
  Person_Serialize,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import type { EditField } from "./use-item-edits";

const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

function Property({
  label,
  error,
  children,
}: {
  label: string;
  error?: string;
  children: ReactNode;
}) {
  return (
    <div className="grid grid-cols-[7rem_1fr] items-start gap-2">
      <dt className="pt-2 text-muted-foreground text-sm">{label}</dt>
      <dd className="flex min-w-0 flex-col gap-1">
        {children}
        {error ? (
          <p className="text-destructive-foreground text-xs" role="alert">
            {error}
          </p>
        ) : null}
      </dd>
    </div>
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
    <p className="text-muted-foreground text-xs">
      {label} by {personName(people.get(by))} on{" "}
      <time dateTime={new Date(at).toISOString()}>{timeFormat.format(new Date(at))}</time>
    </p>
  );
}

/** The editable properties of an item, and who created and last changed it. */
export function ItemProperties({
  detail,
  workflow,
  statuses,
  people,
  errors,
  onEdit,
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
}) {
  const { node, shown_status } = detail;
  return (
    <div className="flex flex-col gap-4">
      <dl className="flex flex-col gap-3">
        <Property error={errors.status} label="Status">
          <StatusEditor
            onChange={onEdit.status}
            statuses={statuses}
            transitions={workflow?.transitions ?? null}
            value={shown_status}
          />
        </Property>
        <Property error={errors.priority} label="Priority">
          <PriorityEditor onChange={onEdit.priority} value={node.priority} />
        </Property>
        <Property error={errors.start_date} label="Start date">
          <DateEditor label="Start date" onChange={onEdit.startDate} value={node.start_date} />
        </Property>
        <Property error={errors.due_date} label="Due date">
          <DateEditor label="Due date" onChange={onEdit.dueDate} value={node.due_date} />
        </Property>
        <Property error={errors.assignees} label="Assignees">
          <AssigneesEditor onChange={onEdit.assignees} people={people} value={node.assignees} />
        </Property>
      </dl>
      <div className="flex flex-col gap-1">
        <Stamp at={node.audit.created_at} by={node.audit.created_by} label="Created" people={people} />
        <Stamp at={node.audit.updated_at} by={node.audit.updated_by} label="Updated" people={people} />
      </div>
    </div>
  );
}
