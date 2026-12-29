import { type LucideIcon, ShapesIcon, SignalIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ItemKey, KindIcon } from "@/components/marks";
import { ItemMarkerBadges } from "@/features/markers/marker-badge";
import type {
  ItemRow_Serialize,
  LocalDate,
  PersonId,
  Person_Serialize,
  StatusId,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { AssigneeCell } from "./cells/assignee-cell";
import { DueDateCell, StartDateCell } from "./cells/due-date-cell";
import type { CellEdit } from "./cells/editable-cell";
import { PriorityCell } from "./cells/priority-cell";
import { StatusCell } from "./cells/status-cell";
import type { SortColumn } from "./list-search";
import { ZONE, ZONE_START } from "./row-layout";

export type CellContext = {
  /** The statuses of every workflow, to name the one a row is shown with. */
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  /** The list's project's workflow, and its live statuses in display order, for the status editor. */
  workflow: Workflow_Serialize | null;
  workflowStatuses: readonly Status_Serialize[];
  /** The local calendar day a due date is overdue before. */
  today: LocalDate;
};

/** The fields of a row that a cell edits in place. */
export type EditableField = "status" | "priority" | "assignees" | "due";

export type Column = {
  id: string;
  /** The zone's name in the column-name line; the accessible name of an icon-only header. */
  header: string;
  /** Set for a zone whose header is an icon with a tooltip instead of text. */
  icon?: LucideIcon;
  /** What a click on the header sorts by; the column has no order of its own when absent. */
  sort?: SortColumn;
  /** The display of the zone's cells (the start date's is hidden in a narrow pane). */
  zone: string;
  /** `edit` is the open state of the cell's editor, for the columns that have one. */
  cell: (
    row: ItemRow_Serialize,
    context: CellContext,
    edit: (field: EditableField) => CellEdit,
  ) => ReactNode;
};

/** Due before today, and not in a done status: the "overdue" of the filter bar's preset. */
function isOverdue(row: ItemRow_Serialize, context: CellContext): boolean {
  const { due_date } = row.node;
  if (!due_date || due_date >= context.today) return false;
  const status = row.shown_status ? context.statuses.get(row.shown_status) : undefined;
  return status?.category !== "done";
}

export const COLUMNS: Column[] = [
  {
    id: "priority",
    header: "Priority",
    icon: SignalIcon,
    sort: "priority",
    zone: ZONE,
    cell: (row, _context, edit) => <PriorityCell edit={edit("priority")} row={row} />,
  },
  {
    id: "key",
    header: "Key",
    sort: "rank",
    zone: ZONE,
    cell: ({ node }) => <ItemKey>{node.key}</ItemKey>,
  },
  {
    id: "kind",
    header: "Kind",
    icon: ShapesIcon,
    zone: ZONE,
    cell: ({ node }) => (node.kind === "project" ? null : <KindIcon kind={node.kind} />),
  },
  {
    id: "title",
    header: "Title",
    sort: "title",
    zone: ZONE,
    cell: ({ node }) => (
      <div className="flex min-w-0 items-center gap-2">
        <button
          className="block min-w-0 max-w-full cursor-pointer truncate rounded-sm text-left font-medium text-ui outline-none"
          data-row-focus
          type="button"
        >
          {node.title}
        </button>
        <ItemMarkerBadges id={node.id} />
      </div>
    ),
  },
  {
    id: "status",
    header: "Status",
    sort: "status",
    zone: ZONE,
    cell: (row, context, edit) => <StatusCell context={context} edit={edit("status")} row={row} />,
  },
  {
    id: "assignees",
    header: "Assignees",
    zone: ZONE,
    cell: (row, context, edit) => (
      <AssigneeCell context={context} edit={edit("assignees")} row={row} />
    ),
  },
  {
    id: "start",
    header: "Start",
    sort: "start_date",
    zone: ZONE_START,
    cell: ({ node }, context) => <StartDateCell date={node.start_date} today={context.today} />,
  },
  {
    id: "due",
    header: "Due",
    sort: "due_date",
    zone: ZONE,
    cell: (row, context, edit) => (
      <DueDateCell
        edit={edit("due")}
        overdue={isOverdue(row, context)}
        row={row}
        today={context.today}
      />
    ),
  },
];
