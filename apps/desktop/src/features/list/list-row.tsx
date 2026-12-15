import { type ReactNode, useState } from "react";
import { ItemRow } from "@/components/item-row/item-row";
import { ErrorSlot } from "./cells/error-slot";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { COLUMNS, type CellContext, type EditableField } from "./columns";
import { ROW_TEMPLATE } from "./row-layout";
import { RowMenu } from "./row-menu";

/**
 * One row of the list (docs/design.md section 6.3). A click on it opens the item; the cells that
 * are edited in place and the row's context menu share which of the editors is open. `selected`
 * is the row whose item is open in the detail panel. `handle` is the drag handle of a list in
 * manual order, drawn in the row's left padding from inside its first cell.
 */
export function ListRow({
  row,
  context,
  selected = false,
  handle,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  selected?: boolean;
  handle?: ReactNode;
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
        <ItemRow
          // 36 px, plus the error slot's line while a refusal shows.
          className="group/row relative h-auto grid-rows-[calc(--spacing(9)-1px)_auto] cursor-pointer"
          onClick={() => onOpenItem(row.node.id)}
          selected={selected}
          template={ROW_TEMPLATE}
        >
          <ErrorSlot value={slot}>
            {COLUMNS.map((column, index) => (
              <div className={column.zone} key={column.id} role="cell">
                {column.cell(row, context, edit)}
                {index === 0 ? handle : null}
              </div>
            ))}
          </ErrorSlot>
          <div className="col-span-full flex justify-end empty:hidden" ref={setSlot} />
        </ItemRow>
      }
    />
  );
}
