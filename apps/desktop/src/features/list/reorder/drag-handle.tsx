import type { DraggableAttributes } from "@dnd-kit/core";
import type { useSortable } from "@dnd-kit/sortable";
import { GripVerticalIcon } from "lucide-react";
import { cn } from "@/lib/utils";

/**
 * The handle a row is picked up by (docs/design.md section 6.3): in the row's left padding, shown
 * while the row is hovered or the handle has the focus. A click on it does not open the item.
 * `activatorRef`, `attributes` and `listeners` come from the row's `useSortable`.
 */
export function DragHandle({
  label,
  disabled,
  activatorRef,
  attributes,
  listeners,
}: {
  label: string;
  disabled: boolean;
  activatorRef: (node: HTMLElement | null) => void;
  attributes: DraggableAttributes;
  listeners: ReturnType<typeof useSortable>["listeners"];
}) {
  return (
    <div className="absolute inset-y-0 start-0 w-3">
      <button
        aria-label={label}
        className={cn(
          "flex size-full items-center justify-center rounded-sm text-muted-foreground outline-none",
          "opacity-0 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring group-hover/row:opacity-100",
          disabled ? "cursor-default" : "cursor-grab hover:text-foreground active:cursor-grabbing",
        )}
        disabled={disabled}
        onClick={(event) => event.stopPropagation()}
        ref={activatorRef}
        type="button"
        {...attributes}
        {...listeners}
      >
        <GripVerticalIcon aria-hidden className="size-3" />
      </button>
    </div>
  );
}
