import { useState } from "react";
import { ItemKey, KindIcon, StatusMark } from "@/components/marks";
import { Popover, PopoverPopup, PopoverTitle } from "@/components/ui/popover";
import type { LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import { fullDayLabel, itemsOn, type Placed } from "./calendar-days";

const cellOf = (day: LocalDate) => document.querySelector<HTMLElement>(`[data-day="${day}"]`);

/**
 * The popover of a day (docs/design.md section 6.11): every item on it as rows (6.3), opened by
 * the day's "+N more" and by Enter on the day. Choosing a row opens the item's panel; Esc closes the
 * popover and the focus goes back to the day. `day` is the day shown, `null` while closed. The
 * rows scroll under the day's title when there are more than fit, and a row that takes the focus
 * scrolls into view.
 */
export function DayPopover({
  day,
  placed,
  statuses,
  openItem,
  onClose,
  onOpenItem,
}: {
  day: LocalDate | null;
  placed: readonly Placed[];
  statuses: ReadonlyMap<string, Status_Serialize>;
  openItem: string | undefined;
  onClose: () => void;
  onOpenItem: (id: string) => void;
}) {
  // The day stays named while the popover fades out.
  const [at, setAt] = useState(day);
  if (day !== null && day !== at) setAt(day);
  return (
    <Popover
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open={day !== null}
    >
      {at === null ? null : (
        <PopoverPopup
          align="start"
          anchor={() => cellOf(at)}
          className="w-80"
          finalFocus={() => cellOf(at)}
        >
          <div className="-mx-4 -my-3 flex min-w-0 flex-1 flex-col" data-slot="calendar-day-items">
            <PopoverTitle className="px-4 pb-1 font-medium text-muted-foreground text-xs leading-5">
              {fullDayLabel(at)}
            </PopoverTitle>
            <div
              className="flex min-h-0 max-h-72 flex-col overflow-y-auto overscroll-contain"
              data-slot="calendar-day-list"
            >
              {itemsOn(placed, at).map(({ row }) => {
                const { node } = row;
                const status = row.shown_status ? statuses.get(row.shown_status) : undefined;
                return (
                  <button
                    className={cn(
                      "flex h-8 w-full min-w-0 shrink-0 items-center gap-2 px-4 text-left text-ui outline-none hover:bg-accent focus-visible:inset-ring-2 focus-visible:inset-ring-ring",
                      node.id === openItem && "bg-brand-subtle hover:bg-brand-subtle",
                    )}
                    key={node.id}
                    onClick={() => {
                      onClose();
                      onOpenItem(node.id);
                    }}
                    type="button"
                  >
                    {status ? (
                      <StatusMark category={status.category} color={status.color} label={status.name} />
                    ) : null}
                    <ItemKey>{node.key}</ItemKey>
                    {node.kind === "project" ? null : <KindIcon kind={node.kind} />}
                    <span
                      className={cn(
                        "min-w-0 truncate",
                        status?.category === "done" && "text-muted-foreground",
                      )}
                    >
                      {node.title}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        </PopoverPopup>
      )}
    </Popover>
  );
}
