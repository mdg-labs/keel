import { useState } from "react";
import { TableCell, TableRow } from "@/components/ui/table";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { COLUMNS, type CellContext, type EditableField } from "./columns";
import { RowMenu } from "./row-menu";

/**
 * One row of the list. A click on it opens the item; the cells that are edited in place and the
 * row's context menu share which of the editors is open.
 */
export function ListRow({
  row,
  context,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  onOpenItem: (id: string) => void;
}) {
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
        <TableRow className="cursor-pointer" onClick={() => onOpenItem(row.node.id)}>
          {COLUMNS.map((column) => (
            <TableCell key={column.id}>{column.cell(row, context, edit)}</TableCell>
          ))}
        </TableRow>
      }
    />
  );
}
