import { type ReactElement, type ReactNode, useEffect } from "react";
import { Spinner } from "@/components/ui/spinner";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";

/** What a row asks of one of its cells: whether the cell's editor is open, and to open or close it. */
export type CellEdit = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
};

/**
 * A list cell whose value is edited in place. `children` is the cell's value (or its placeholder
 * when it has none); the cell is one button that opens the editor `editor` builds around it, so a
 * cell with no value opens it too. While a command is in flight the cell shows a spinner and does
 * not open, and neither does it in a read-only workspace, where the button is disabled and the
 * value stays readable; a refused command's message (`error`) stays under the value, which is the old one
 * until the list is refreshed.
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
  children: ReactNode;
}) {
  const { open, onOpenChange } = edit;
  const readOnly = useReadOnly();
  // A command in flight closes the editor and keeps it closed: its value is the old one until the
  // list is refreshed, and a second edit from it would write over the first.
  useEffect(() => {
    if (pending && open) onOpenChange(false);
  }, [pending, open, onOpenChange]);

  const trigger = (
    <button
      aria-busy={pending}
      aria-label={`${label}: ${summary}`}
      className={cn(
        "-mx-1 inline-flex min-h-7 max-w-full cursor-pointer items-center gap-1.5 rounded-md px-1 outline-none",
        "hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring",
        "disabled:cursor-default disabled:hover:bg-transparent",
      )}
      disabled={readOnly}
      type="button"
    >
      {children}
      {pending ? <Spinner className="size-3.5 text-muted-foreground" /> : null}
    </button>
  );
  return (
    <div
      className="inline-flex max-w-full flex-col items-start gap-1"
      onClick={(event) => event.stopPropagation()}
    >
      {editor(trigger, {
        open: open && !pending && !readOnly,
        onOpenChange: (next) => {
          if (!(next && pending)) onOpenChange(next);
        },
      })}
      {error ? (
        <p className="max-w-64 text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
