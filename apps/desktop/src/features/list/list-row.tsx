import { useState } from "react";
import { ErrorSlot } from "./cells/error-slot";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import { COLUMNS, type CellContext, type EditableField } from "./columns";
import { ROW, ROW_FOCUS } from "./row-layout";
import { RowMenu } from "./row-menu";

/**
 * One row of the list (docs/design.md section 6.3). A click on it opens the item; the cells that
 * are edited in place and the row's context menu share which of the editors is open. `selected`
 * is the row whose item is open in the detail panel.
 */
export function ListRow({
  row,
  context,
  selected = false,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  selected?: boolean;
  onOpenItem: (id: string) => void;
}) {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [editing, setEditing] = useState<EditableField | null>(null);
  const edit = (field: EditableField) => ({
    open: editing === field,
    onOpenChange: (open: boolean) =>
      setEditing((current) => (open ? field : current === field ? null : current)),
  });
  return (
    <RowMenu
      item={row.node}
      onEdit={setEditing}
      row={
        <div
          aria-selected={selected || undefined}
          className={cn(
            ROW,
            ROW_FOCUS,
            // 36 px, plus the error slot's line while a refusal shows.
            "h-auto grid-rows-[calc(--spacing(9)-1px)_auto] cursor-pointer text-ui hover:bg-accent",
            selected && "bg-brand-subtle hover:bg-brand-subtle",
          )}
          data-selected={selected || undefined}
          onClick={() => onOpenItem(row.node.id)}
          role="row"
        >
          <ErrorSlot value={slot}>
            {COLUMNS.map((column) => (
              <div className={column.zone} key={column.id} role="cell">
                {column.cell(row, context, edit)}
              </div>
            ))}
          </ErrorSlot>
          <div className="col-span-full flex justify-end empty:hidden" ref={setSlot} />
        </div>
      }
    />
  );
}
