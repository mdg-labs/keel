import { CalendarCheckIcon, CalendarPlusIcon } from "lucide-react";
import { Chip } from "@/components/marks";
import { useItemEdits } from "@/features/item-detail/use-item-edits";
import { DateText } from "@/features/items/date-text";
import { DateEditor, formatLocalDate } from "@/features/items/editors/date";
import type { ItemRow_Serialize, LocalDate } from "@/lib/bindings.gen";
import { type CellEdit, EditableCell } from "./editable-cell";

const NO_DATE = <span className="text-muted-foreground">&mdash;</span>;

/** The start date of a row as a chip; it is read here, and edited in the item's panel. */
export function StartDateCell({ date, today }: { date: LocalDate | null; today: LocalDate }) {
  if (!date) return NO_DATE;
  return (
    <Chip icon={<CalendarPlusIcon />}>
      <DateText date={date} today={today} />
    </Chip>
  );
}

/**
 * The due date of a row as a chip, relative to `today`, in the overdue colour when `overdue`: opens a calendar; "Clear
 * due date" removes it.
 */
export function DueDateCell({
  row,
  edit,
  overdue,
  today,
}: {
  row: ItemRow_Serialize;
  edit: CellEdit;
  overdue: boolean;
  today: LocalDate;
}) {
  const { run, errors, pending } = useItemEdits();
  const { due_date } = row.node;
  return (
    <EditableCell
      chip={due_date ? { icon: <CalendarCheckIcon />, overdue } : undefined}
      edit={edit}
      editor={(trigger, { open, onOpenChange }) => (
        <DateEditor
          label="Due date"
          onChange={(next) =>
            void run("due_date", {
              type: "update_item",
              id: row.node.id,
              due_date: next === null ? { type: "clear" } : { type: "set", value: next },
            })
          }
          onOpenChange={onOpenChange}
          open={open}
          trigger={trigger}
          value={due_date}
        />
      )}
      error={errors.due_date}
      label="Due date"
      pending={pending}
      summary={due_date ? formatLocalDate(due_date) : "No due date"}
    >
      {due_date ? <DateText date={due_date} today={today} /> : NO_DATE}
    </EditableCell>
  );
}
