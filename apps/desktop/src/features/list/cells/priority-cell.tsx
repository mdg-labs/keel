import { PriorityMark } from "@/components/marks";
import { useItemEdits } from "@/features/item-detail/use-item-edits";
import { PriorityEditor } from "@/features/items/editors/priority";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { type CellEdit, EditableCell } from "./editable-cell";

const LABELS = { low: "Low", medium: "Medium", high: "High", urgent: "Urgent" } as const;

/** The priority of a row: opens the priority editor; "No priority" clears it. */
export function PriorityCell({ row, edit }: { row: ItemRow_Serialize; edit: CellEdit }) {
  const { run, errors, pending } = useItemEdits();
  const { priority } = row.node;
  return (
    <EditableCell
      edit={edit}
      editor={(trigger, { open, onOpenChange }) => (
        <PriorityEditor
          onChange={(next) =>
            void run("priority", {
              type: "update_item",
              id: row.node.id,
              priority: next === null ? { type: "clear" } : { type: "set", value: next },
            })
          }
          onOpenChange={onOpenChange}
          open={open}
          trigger={trigger}
          value={priority}
        />
      )}
      error={errors.priority}
      label="Priority"
      pending={pending}
      summary={priority ? LABELS[priority] : "No priority"}
    >
      <PriorityMark priority={priority} />
      {priority ? <span className="truncate">{LABELS[priority]}</span> : null}
    </EditableCell>
  );
}
