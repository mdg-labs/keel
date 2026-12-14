import { useItemEdits } from "@/features/item-detail/use-item-edits";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { AvatarStack } from "@/components/marks";
import { DELETED_PERSON } from "@/features/items/assignees";
import { AssigneesEditor, personName } from "@/features/items/editors/assignees";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import type { CellContext } from "../columns";
import { type CellEdit, EditableCell } from "./editable-cell";

/**
 * The assignees of a row: opens the assignee editor in a popover. A change closes the popover,
 * so that the next one is made from the list the refresh brings back.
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
                  void run("assignees", { type: "set_assignees", id: row.node.id, persons });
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
      pending={pending}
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
