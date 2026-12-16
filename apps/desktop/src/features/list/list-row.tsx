import { type ReactNode, useState } from "react";
import { ItemRow } from "@/components/item-row/item-row";
import { DeleteItemDialog } from "@/features/items/delete-item";
import { ErrorSlot } from "./cells/error-slot";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { COLUMNS, type CellContext, type EditableField } from "./columns";
import { onRowKeyDown } from "./keyboard";
import { ROW_TEMPLATE } from "./row-layout";
import { RowMenu } from "./row-menu";

/**
 * One row of the list (docs/design.md section 6.3). A click on it opens the item; the cells that
 * are edited in place and the row's context menu share which of the editors is open. `selected`
 * is the row whose item is open in the detail panel. `handle` is the drag handle of a list in
 * manual order, drawn in the row's left padding from inside its first cell. The keys of the
 * focused row that change it (`s`, `p`, `a`, `d` and Delete) open the same editors and the same
 * confirmation as the context menu. A row, or a control in it, that scrolls into view stops below
 * what is sticky above it: the column-name line, and in a group (`grouped`) the group header under
 * it as well.
 */
export function ListRow({
  row,
  context,
  selected = false,
  handle,
  grouped = false,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  selected?: boolean;
  handle?: ReactNode;
  /** The row is inside a group of a grouped list, under the group's sticky header. */
  grouped?: boolean;
  onOpenItem: (id: string) => void;
}) {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [editing, setEditing] = useState<EditableField | null>(null);
  const [deleting, setDeleting] = useState(false);
  const readOnly = useReadOnly();
  const edit = (field: EditableField) => ({
    open: editing === field,
    onOpenChange: (open: boolean) =>
      setEditing((current) => (open ? field : current === field ? null : current)),
  });
  return (
    <>
      <RowMenu
        onDelete={() => setDeleting(true)}
        onEdit={setEditing}
        row={
          <ItemRow
            // 36 px, plus the error slot's line while a refusal shows. The scroll margin is what is
            // sticky above the rows: the 28 px column-name line, and in a group the 32 px header. The
            // row has it, and so has every control in it, because the browser scrolls for the
            // control that gets the focus with Tab, not for its row.
            className={cn(
              "group/row relative h-auto grid-rows-[calc(--spacing(9)-1px)_auto] cursor-pointer",
              grouped
                ? "scroll-mt-15 [&_:is(a,button,input,select,textarea,[tabindex])]:scroll-mt-15"
                : "scroll-mt-7 [&_:is(a,button,input,select,textarea,[tabindex])]:scroll-mt-7",
            )}
            data-item-id={row.node.id}
            onClick={() => onOpenItem(row.node.id)}
            onKeyDown={(event) =>
              onRowKeyDown(event, {
                edit: setEditing,
                remove: () => setDeleting(true),
                readOnly,
              })
            }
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
      {deleting ? <DeleteItemDialog item={row.node} onClose={() => setDeleting(false)} /> : null}
    </>
  );
}
