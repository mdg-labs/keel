import { ClockIcon, TriangleAlertIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { ItemKey, StatusMark } from "@/components/marks";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { ItemRow_Serialize, LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import { isOverdue } from "./calendar-days";

const NO_VIOLATIONS: readonly string[] = [];

/**
 * An item on the calendar (docs/design.md section 6.11): the card of 6.4 as a 22 px chip with its
 * status mark, its title and its key at the right. The title truncates; the key is the first thing
 * to go when the chip is too narrow, since it wraps below the line and the chip clips it. The full
 * line is in the tooltip, and the button's name is the title, the status and "overdue", joined by
 * commas. A done item has a muted title and an item past its due day that is not
 * done carries a clock in `--overdue` before its key. `selected` is an item whose panel is open;
 * `continuesBefore` and `continuesAfter` are the ends of a bar that goes on in the week before or
 * after, drawn square. The chip is the button that opens the item: the rest of `props` and its
 * `ref` go to that button, so that a wrapper can make it draggable. `dragging` is the chip that
 * is being dragged, which leaves a dashed outline of its place; `lifted` is the one in the hand
 * of a drag (6.4); neither shows the tooltip. `handles` are the drag handles at the ends of a
 * span, drawn over the chip and shown on hover and on keyboard focus. `violations` are the texts
 * of the dependencies the item starts before the due day of (6.11): a warning icon in
 * `--destructive` before the key, a line each in the tooltip, and part of the button's name.
 */
export function ItemChip({
  row,
  status,
  today,
  selected = false,
  continuesBefore = false,
  continuesAfter = false,
  dragging = false,
  lifted = false,
  handles,
  violations = NO_VIOLATIONS,
  className,
  ...props
}: ComponentProps<"button"> & {
  row: ItemRow_Serialize;
  status: Status_Serialize | undefined;
  today: LocalDate;
  selected?: boolean;
  continuesBefore?: boolean;
  continuesAfter?: boolean;
  dragging?: boolean;
  lifted?: boolean;
  handles?: ReactNode;
  violations?: readonly string[];
}) {
  const { node } = row;
  const done = status?.category === "done";
  const overdue = isOverdue(node, status?.category, today);
  // The button is named for what its marks say too, since they are not read as its content.
  const label = [node.title, status?.name, overdue ? "overdue" : undefined, ...violations].filter(Boolean).join(", ");
  return (
    <Tooltip disabled={dragging || lifted}>
      <TooltipTrigger
        render={
          <button
            aria-label={label}
            className={cn(
              "group/chip relative z-10 flex h-5.5 min-w-0 flex-wrap content-start items-center gap-x-1.5 overflow-hidden rounded-control border border-card-border bg-card px-1.5 text-left text-card-foreground text-ui leading-5 outline-none transition-colors duration-(--motion-fast) hover:border-card-border-hover focus-visible:ring-2 focus-visible:ring-ring",
              selected && "bg-brand-subtle",
              continuesBefore && "rounded-s-none border-s-0",
              continuesAfter && "rounded-e-none border-e-0",
              dragging && "border-card-border-hover border-dashed bg-transparent *:invisible",
              lifted && "rotate-2 cursor-grabbing shadow-lg/5 motion-reduce:rotate-0",
              className,
            )}
            data-done={done || undefined}
            data-dragging={dragging || undefined}
            data-item-id={node.id}
            data-selected={selected || undefined}
            data-slot="calendar-chip"
            type="button"
            {...props}
          />
        }
      >
        <span className="flex max-w-full min-w-0 items-center gap-1.5">
          {status ? (
            <StatusMark category={status.category} color={status.color} label={status.name} />
          ) : null}
          <span className={cn("truncate", done && "text-muted-foreground")}>{node.title}</span>
        </span>
        <span className="ms-auto flex shrink-0 items-center gap-1">
          {overdue ? (
            <ClockIcon aria-label="Overdue" className="size-3 text-overdue" role="img" />
          ) : null}
          {violations.length > 0 ? (
            <TriangleAlertIcon
              aria-label={violations.join(", ")}
              className="size-3 text-destructive"
              data-slot="calendar-chip-violation"
              role="img"
            />
          ) : null}
          <ItemKey>{node.key}</ItemKey>
        </span>
        {handles}
      </TooltipTrigger>
      <TooltipPopup>
        <span className="font-mono text-muted-foreground">{node.key}</span> {node.title}
        {violations.map((text) => (
          <span className="block" key={text}>
            {text}
          </span>
        ))}
      </TooltipPopup>
    </Tooltip>
  );
}
