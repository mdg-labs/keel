import {
  CalendarCheckIcon,
  CircleDotIcon,
  SignalIcon,
  Trash2Icon,
  UserIcon,
} from "lucide-react";
import { type ComponentType, type ReactElement, useRef, useState } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuPopup,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { DeleteItemDialog } from "@/features/items/delete-item";
import type { Node_Serialize } from "@/lib/bindings.gen";
import type { EditableField } from "./columns";

const ACTIONS: { field: EditableField; label: string; Icon: ComponentType }[] = [
  { field: "status", label: "Change status", Icon: CircleDotIcon },
  { field: "priority", label: "Change priority", Icon: SignalIcon },
  { field: "assignees", label: "Change assignees", Icon: UserIcon },
  { field: "due", label: "Change due date", Icon: CalendarCheckIcon },
];

/**
 * The context menu of a list row (`row` is the row element it opens on, `item` its item): one action
 * for each cell that is edited in place, and "Delete", which asks for confirmation. An edit action
 * asks for that cell's editor once the menu has closed, so that the editor does not open while the
 * menu still holds the focus.
 */
export function RowMenu({
  row,
  item,
  onEdit,
}: {
  row: ReactElement;
  item: Node_Serialize;
  onEdit: (field: EditableField) => void;
}) {
  const chosen = useRef<EditableField | null>(null);
  const [deleting, setDeleting] = useState(false);
  return (
    <>
      <ContextMenu
        onOpenChange={(open) => {
          if (open) chosen.current = null;
        }}
        onOpenChangeComplete={(open) => {
          const field = chosen.current;
          chosen.current = null;
          if (!open && field) onEdit(field);
        }}
      >
        <ContextMenuTrigger render={row} />
        <ContextMenuPopup align="start">
          {ACTIONS.map(({ field, label, Icon }) => (
            <ContextMenuItem
              key={field}
              onClick={() => {
                chosen.current = field;
              }}
            >
              <Icon />
              {label}
            </ContextMenuItem>
          ))}
          <ContextMenuSeparator />
          <ContextMenuItem onClick={() => setDeleting(true)} variant="destructive">
            <Trash2Icon />
            Delete…
          </ContextMenuItem>
        </ContextMenuPopup>
      </ContextMenu>
      {deleting ? <DeleteItemDialog item={item} onClose={() => setDeleting(false)} /> : null}
    </>
  );
}
