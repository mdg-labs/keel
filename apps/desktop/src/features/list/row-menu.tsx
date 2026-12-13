import { type ReactElement, useRef } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuPopup,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import type { EditableField } from "./columns";

const ACTIONS: { field: EditableField; label: string }[] = [
  { field: "status", label: "Change status" },
  { field: "priority", label: "Change priority" },
  { field: "assignees", label: "Change assignees" },
  { field: "due", label: "Change due date" },
];

/**
 * The context menu of a list row (`row` is the row element it opens on): one action for each cell
 * that is edited in place. An action asks for that cell's editor once the menu has closed, so that
 * the editor does not open while the menu still holds the focus.
 */
export function RowMenu({
  row,
  onEdit,
}: {
  row: ReactElement;
  onEdit: (field: EditableField) => void;
}) {
  const chosen = useRef<EditableField | null>(null);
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
        {ACTIONS.map(({ field, label }) => (
          <ContextMenuItem
            key={field}
            onClick={() => {
              chosen.current = field;
            }}
          >
            {label}
          </ContextMenuItem>
        ))}
      </ContextMenuPopup>
    </ContextMenu>
  );
}
