import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Assignees } from "@/features/items/assignees";
import { PriorityBadge } from "@/features/items/priority";
import { StatusBadge } from "@/features/items/status-badge";
import type {
  ItemRow_Serialize,
  LocalDate,
  NodeKind,
  PersonId,
  Person_Serialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import type { SortColumn } from "./list-search";

export type CellContext = {
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  people: ReadonlyMap<PersonId, Person_Serialize>;
};

export type Column = {
  id: string;
  header: string;
  /** What a click on the header sorts by; the column has no order of its own when absent. */
  sort?: SortColumn;
  cell: (row: ItemRow_Serialize, context: CellContext) => ReactNode;
};

const KINDS: Record<NodeKind, string> = {
  project: "Project",
  epic: "Epic",
  task: "Task",
  subtask: "Subtask",
};

const dateFormat = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});

/** A date-only value (open question Q11), shown as the calendar day it names in any time zone. */
function DateCell({ date }: { date: LocalDate | null }) {
  if (!date) return <span className="text-muted-foreground">&mdash;</span>;
  const parsed = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(parsed.getTime())) return <>{date}</>;
  return <time dateTime={date}>{dateFormat.format(parsed)}</time>;
}

export const COLUMNS: Column[] = [
  {
    id: "key",
    header: "Key",
    sort: "rank",
    cell: ({ node }) => <span className="font-mono text-muted-foreground text-xs">{node.key}</span>,
  },
  {
    id: "title",
    header: "Title",
    sort: "title",
    cell: ({ node }) => (
      <button
        className="max-w-md truncate rounded-sm text-left font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring"
        type="button"
      >
        {node.title}
      </button>
    ),
  },
  {
    id: "kind",
    header: "Kind",
    cell: ({ node }) => <Badge variant="outline">{KINDS[node.kind]}</Badge>,
  },
  {
    id: "status",
    header: "Status",
    sort: "status",
    cell: ({ shown_status }, { statuses }) => (
      <StatusBadge status={shown_status ? statuses.get(shown_status) : null} />
    ),
  },
  {
    id: "priority",
    header: "Priority",
    sort: "priority",
    cell: ({ node }) => <PriorityBadge priority={node.priority} />,
  },
  {
    id: "assignees",
    header: "Assignees",
    cell: ({ node }, { people }) => <Assignees ids={node.assignees} people={people} />,
  },
  {
    id: "start",
    header: "Start",
    sort: "start_date",
    cell: ({ node }) => <DateCell date={node.start_date} />,
  },
  {
    id: "due",
    header: "Due",
    sort: "due_date",
    cell: ({ node }) => <DateCell date={node.due_date} />,
  },
];
