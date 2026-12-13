import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import type {
  ItemRow_Serialize,
  NodeKind,
  PersonId,
  Person_Serialize,
  StatusId,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { AssigneeCell } from "./cells/assignee-cell";
import { DateCell, DueDateCell } from "./cells/due-date-cell";
import type { CellEdit } from "./cells/editable-cell";
import { PriorityCell } from "./cells/priority-cell";
import { StatusCell } from "./cells/status-cell";
import type { SortColumn } from "./list-search";

export type CellContext = {
  /** The statuses of every workflow, to name the one a row is shown with. */
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  /** The list's project's workflow, and its live statuses in display order, for the status editor. */
  workflow: Workflow_Serialize | null;
  workflowStatuses: readonly Status_Serialize[];
};

/** The fields of a row that a cell edits in place. */
export type EditableField = "status" | "priority" | "assignees" | "due";

export type Column = {
  id: string;
  header: string;
  /** What a click on the header sorts by; the column has no order of its own when absent. */
  sort?: SortColumn;
  /** `edit` is the open state of the cell's editor, for the columns that have one. */
  cell: (
    row: ItemRow_Serialize,
    context: CellContext,
    edit: (field: EditableField) => CellEdit,
  ) => ReactNode;
};

const KINDS: Record<NodeKind, string> = {
  project: "Project",
  epic: "Epic",
  task: "Task",
  subtask: "Subtask",
};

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
    cell: (row, context, edit) => <StatusCell context={context} edit={edit("status")} row={row} />,
  },
  {
    id: "priority",
    header: "Priority",
    sort: "priority",
    cell: (row, _context, edit) => <PriorityCell edit={edit("priority")} row={row} />,
  },
  {
    id: "assignees",
    header: "Assignees",
    cell: (row, context, edit) => (
      <AssigneeCell context={context} edit={edit("assignees")} row={row} />
    ),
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
    cell: (row, _context, edit) => <DueDateCell edit={edit("due")} row={row} />,
  },
];
