import { type ReactElement, type ReactNode, useContext, useEffect } from "react";
import { createPortal } from "react-dom";
import { ChipButton } from "@/components/marks";
import { Spinner } from "@/components/ui/spinner";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { ErrorSlot } from "./error-slot";

/** What a row asks of one of its cells: whether the cell's editor is open, and to open or close it. */
export type CellEdit = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
};

/**
 * A list cell whose value is edited in place. `children` is the cell's value (or its placeholder
 * when it has none); the cell is one button that opens the editor `editor` builds around it, so a
 * cell with no value opens it too. While `pending` (a command is in flight, and for the assignees
 * until the row shows its result) the cell shows a spinner and does not open, and neither does it
 * in a read-only workspace, where the button is disabled and the value stays readable; a refused
 * command's message (`error`) stays under the value, which is the old one until the list is
 * refreshed.
 *
 * With `chip` the button is a chip (a date); otherwise it is a quiet button around `children`.
 * A refused command's message is drawn in the row's error slot: a line of its own under the
 * cells, at the row's end, which grows the row only while the message shows.
 *
 * A click in the cell, or in the popup the editor opens (which bubbles through the portal), is not
 * a click on the row, so it does not open the item's panel.
 */
export function EditableCell({
  label,
  summary,
  pending,
  error,
  edit,
  editor,
  chip,
  children,
}: {
  /** What the cell edits, for the name of its button (`Status`). */
  label: string;
  /** The value in words, for the name of its button (`To do`, `No status`). */
  summary: string;
  pending: boolean;
  error: string | undefined;
  edit: CellEdit;
  editor: (trigger: ReactElement, edit: CellEdit) => ReactNode;
  /** Draws the button as a chip with this icon, in the overdue colour when `overdue`. */
  chip?: { icon: ReactNode; overdue: boolean };
  children: ReactNode;
}) {
  const { open, onOpenChange } = edit;
  const readOnly = useReadOnly();
  const slot = useContext(ErrorSlot);
  // A pending cell closes the editor and keeps it closed: its value is the old one until the list
  // is refreshed, and a second edit from it would write over the first.
  useEffect(() => {
    if (pending && open) onOpenChange(false);
  }, [pending, open, onOpenChange]);

  const content = (
    <>
      {children}
      {pending ? <Spinner className="size-3.5 text-muted-foreground" /> : null}
    </>
  );
  const trigger = chip ? (
    <ChipButton
      aria-busy={pending}
      aria-label={`${label}: ${summary}`}
      disabled={readOnly}
      icon={chip.icon}
      overdue={chip.overdue}
    >
      {content}
    </ChipButton>
  ) : (
    <button
      aria-busy={pending}
      aria-label={`${label}: ${summary}`}
      className={cn(
        "inline-flex min-h-7 max-w-full min-w-0 cursor-pointer items-center gap-1.5 rounded-md px-1 outline-none",
        "hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring",
        "disabled:cursor-default disabled:hover:bg-transparent",
      )}
      disabled={readOnly}
      type="button"
    >
      {content}
    </button>
  );
  const message = (
    <p className="max-w-full py-1 text-destructive-foreground text-xs" role="alert">
      {error}
    </p>
  );
  return (
    <div
      // The quiet button's 4 px of padding hangs out into the column's gap, so the value lines up
      // with the column name. The margin is the wrapper's: a negative margin on a button inside a
      // wrapper that takes its content's width leaves the button's text that much short of room.
      // A chip has no padding to hang out, so it stays inside the column.
      className={cn(
        "inline-flex items-center",
        chip ? "max-w-full" : "-mx-1 max-w-[calc(100%+--spacing(2))]",
      )}
      onClick={(event) => event.stopPropagation()}
    >
      {editor(trigger, {
        open: open && !pending && !readOnly,
        onOpenChange: (next) => {
          if (!(next && pending)) onOpenChange(next);
        },
      })}
      {error ? (slot ? createPortal(message, slot) : message) : null}
    </div>
  );
}
