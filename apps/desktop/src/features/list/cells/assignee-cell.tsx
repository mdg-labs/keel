import { useState } from "react";
import { useItemEdits } from "@/features/item-detail/use-item-edits";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { AvatarStack } from "@/components/marks";
import { DELETED_PERSON } from "@/features/items/assignees";
import { AssigneesEditor, personName } from "@/features/items/editors/assignees";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import type { CellContext } from "../columns";
import { type CellEdit, EditableCell } from "./editable-cell";

/** Whether two lists hold the same people, whatever their order. */
function sameSet(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((id) => b.includes(id));
}

/**
 * The assignees of a row: opens the assignee editor in a popover. A change closes the popover and
 * keeps the cell pending until the row it shows has changed, which is later than the answer to the
 * command: `set_assignees` sends the whole list, so an edit made from the list before the refresh
 * would write over the one before it.
 */
export function AssigneeCell({
  row,
  context,
  edit,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  edit: CellEdit;
}) {
  const { run, errors, pending } = useItemEdits();
  const { assignees } = row.node;
  // What the row held when the last change was sent: the cell is pending while it still does.
  const [sent, setSent] = useState<{ updatedAt: number; assignees: string[] } | null>(null);
  const stale =
    sent !== null &&
    row.node.audit.updated_at === sent.updatedAt &&
    sameSet(assignees, sent.assignees);
  return (
    <EditableCell
      edit={edit}
      editor={(trigger, { open, onOpenChange }) => (
        <Popover onOpenChange={onOpenChange} open={open}>
          <PopoverTrigger render={trigger} />
          <PopoverPopup align="start">
            <div className="w-64">
              <AssigneesEditor
                onChange={(persons) => {
                  onOpenChange(false);
                  setSent({ updatedAt: row.node.audit.updated_at, assignees: [...assignees] });
                  void run("assignees", { type: "set_assignees", id: row.node.id, persons }).then(
                    (done) => {
                      if (!done) setSent(null);
                    },
                  );
                }}
                people={context.people}
                startOpen
                value={assignees}
              />
            </div>
          </PopoverPopup>
        </Popover>
      )}
      error={errors.assignees}
      label="Assignees"
      pending={pending || stale}
      summary={
        assignees.length > 0
          ? assignees.map((id) => personName(context.people.get(id))).join(", ")
          : "No assignees"
      }
    >
      <AvatarStack
        people={assignees.map((id) => {
          const person = context.people.get(id);
          return person && !person.tombstone
            ? { id, name: person.display_name }
            : { id, name: DELETED_PERSON, initials: "?" };
        })}
      />
    </EditableCell>
  );
}
