import { StatusMark } from "@/components/marks";
import { StatusEditor } from "@/features/items/editors/status";
import { useItemEdits } from "@/features/item-detail/use-item-edits";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import type { CellContext } from "../columns";
import { type CellEdit, EditableCell } from "./editable-cell";

/** The status of a row: opens the status editor, with the moves the workflow forbids disabled. */
export function StatusCell({
  row,
  context,
  edit,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  edit: CellEdit;
}) {
  const { run, errors, pending } = useItemEdits();
  const status = row.shown_status ? context.statuses.get(row.shown_status) : null;
  return (
    <EditableCell
      edit={edit}
      editor={(trigger, { open, onOpenChange }) => (
        <StatusEditor
          onChange={(next) =>
            void run("status", { type: "set_status", id: row.node.id, status: next })
          }
          onOpenChange={onOpenChange}
          open={open}
          statuses={context.workflowStatuses}
          transitions={context.workflow?.transitions ?? null}
          trigger={trigger}
          value={row.shown_status}
        />
      )}
      error={errors.status}
      label="Status"
      pending={pending}
      summary={status?.name ?? "No status"}
    >
      {status ? (
        <>
          {/* The name is shown beside the mark, so the mark is decorative. */}
          <span aria-hidden className="inline-flex">
            <StatusMark category={status.category} color={status.color} label={status.name} />
          </span>
          <span className="truncate">{status.name}</span>
        </>
      ) : (
        <span className="text-muted-foreground">No status</span>
      )}
    </EditableCell>
  );
}
