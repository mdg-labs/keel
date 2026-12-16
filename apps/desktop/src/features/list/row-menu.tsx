import {
  CalendarCheckIcon,
  CircleDotIcon,
  SignalIcon,
  Trash2Icon,
  UserIcon,
} from "lucide-react";
import { type ComponentType, type ReactElement, useRef } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuPopup,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { useReadOnly } from "@/lib/read-only";
import type { EditableField } from "./columns";

const ACTIONS: { field: EditableField; label: string; Icon: ComponentType }[] = [
  { field: "status", label: "Change status", Icon: CircleDotIcon },
  { field: "priority", label: "Change priority", Icon: SignalIcon },
  { field: "assignees", label: "Change assignees", Icon: UserIcon },
  { field: "due", label: "Change due date", Icon: CalendarCheckIcon },
];

/**
 * The context menu of a list row (`row` is the row element it opens on): one action for each cell
 * that is edited in place, and "Delete", which the row answers with its confirmation. An edit
 * action asks for that cell's editor once the menu has closed, so that the editor does not open
 * while the menu still holds the focus. The edit actions and "Delete" are disabled in a read-only workspace.
 */
export function RowMenu({
  row,
  onEdit,
  onDelete,
}: {
  row: ReactElement;
  onEdit: (field: EditableField) => void;
  onDelete: () => void;
}) {
  const chosen = useRef<EditableField | null>(null);
  const readOnly = useReadOnly();
  return (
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
            disabled={readOnly}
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
        <ContextMenuItem disabled={readOnly} onClick={onDelete} variant="destructive">
          <Trash2Icon />
          Delete…
        </ContextMenuItem>
      </ContextMenuPopup>
    </ContextMenu>
  );
}
