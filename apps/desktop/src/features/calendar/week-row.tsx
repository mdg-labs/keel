import { type CSSProperties, type Ref, useMemo } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import type { LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import {
  dayLabel,
  fitWeek,
  fullDayLabel,
  itemsOn,
  layoutWeek,
  type Placed,
  type Segment,
  weekdayOf,
} from "./calendar-days";
import { DraggableChip, useCalendarDnd } from "./dnd/calendar-dnd";
import type { Violations } from "./violations";

/** The height of a chip and the gap between two lines of them, in px (docs/design.md section 6.11). */
export const CHIP_HEIGHT = 22;
export const LINE_GAP = 2;
/** The height of the line that holds a day's number. */
export const NUMBER_HEIGHT = 24;

/** The side margin of a chip, which a bar that goes on past the end of the week does not have on that side. */
const MARGIN = 2;

/**
 * The width of one day as a chip in a day cell sees it: the cell's content and its 1 px hairline.
 * A scaled display draws the hairline under 1 px, so a day is held to a seventh of its week's row
 * (`100cqw`: the row is a size container), or a bar would be too wide. The 0.02 px are more than
 * the layout's rounding of a cell's width, so that at 100% the cell's own width counts. When scaled
 * they let a bar that goes on into the next week a fraction of a pixel past its row, which the row
 * clips, or the calendar would scroll sideways.
 */
const DAY_WIDTH = "min(100% + 1px, 100cqw / 7 + 0.02px)";

/** The width and margin of a chip that covers `segment.length` day cells. */
function barStyle(segment: Segment): CSSProperties {
  const start = segment.continuesBefore ? 0 : MARGIN;
  const end = segment.continuesAfter ? 0 : MARGIN;
  const hairline = segment.continuesAfter ? 0 : 1;
  return {
    marginInlineStart: start,
    width: `calc(${segment.length} * ${DAY_WIDTH} - ${start + end + hairline}px)`,
  };
}

type Slot =
  | { type: "chip"; segment: Segment }
  | { type: "space" }
  | { type: "more"; segments: Segment[] };

/** What a day cell holds, line by line from the first: its chips, a space for each bar that passes through, and "+N more". */
function slotsOf(column: number, visible: readonly Segment[], more: readonly Segment[], lines: number | null) {
  const slots: Slot[] = [];
  for (const segment of visible) {
    if (segment.column > column || column >= segment.column + segment.length) continue;
    slots[segment.lane] = segment.column === column ? { type: "chip", segment } : { type: "space" };
  }
  if (more.length > 0 && lines !== null) slots[lines - 1] = { type: "more", segments: [...more] };
  return Array.from({ length: slots.length }, (_, lane) => slots[lane] ?? { type: "space" as const });
}

/** How many chip-shaped skeletons a day cell holds while loading, by the day of the month. */
const SKELETON_LINES = [0, 1, 0, 2];

const NO_MORE: Segment[][] = Array.from({ length: 7 }, () => []);

/**
 * One week of the calendar: seven day cells side by side, each with its number and, under it, the
 * chips of the items on it. A bar starts in the first day cell it is on and is as wide as the cells
 * it covers, with a space under it in each of those cells that keeps the lines of the cells
 * aligned. `capacity` is how many lines a day cell has room for, `null` for as many as it needs: a
 * day with more than that shows "+N more" in its last line, which `onOpenDay` opens. `month` is
 * a day of the month shown, whose weeks hold the days of the months around it, drawn muted.
 */
export function WeekRow({
  week,
  placed,
  statuses,
  today,
  month,
  weekend,
  capacity,
  openItem,
  tabDay,
  skeleton,
  violations,
  onOpenItem,
  onOpenDay,
  className,
  ref,
}: {
  week: readonly LocalDate[];
  placed: readonly Placed[];
  statuses: ReadonlyMap<string, Status_Serialize>;
  today: LocalDate;
  month: LocalDate | null;
  weekend: ReadonlySet<number>;
  capacity: number | null;
  openItem: string | undefined;
  tabDay: LocalDate;
  /** Draws chip-shaped skeletons in some day cells while the items are read. */
  skeleton: boolean;
  /** The items that start before the due day of what they depend on, with the text of each mark. */
  violations: Violations;
  onOpenItem: (id: string) => void;
  onOpenDay: (day: LocalDate) => void;
  className?: string;
  ref?: Ref<HTMLDivElement>;
}) {
  const segments = useMemo(() => layoutWeek(week, placed), [week, placed]);
  const fit = useMemo(
    () =>
      capacity === null
        ? { visible: segments, more: NO_MORE }
        : fitWeek(segments, capacity),
    [segments, capacity],
  );
  const lines = capacity === null ? null : Math.max(1, capacity);
  const { over } = useCalendarDnd();
  return (
    <div className={cn("@container flex min-h-0 min-w-0 overflow-x-clip", className)} ref={ref} role="row">
      {week.map((day, column) => {
        const outside = month !== null && day.slice(0, 7) !== month.slice(0, 7);
        const isToday = day === today;
        const isWeekend = weekend.has(weekdayOf(day));
        const count = itemsOn(placed, day).length;
        return (
          <div
            aria-current={isToday ? "date" : undefined}
            aria-label={`${fullDayLabel(day)}${count > 0 ? `, ${count} ${count === 1 ? "item" : "items"}` : ""}`}
            className={cn(
              "flex min-w-0 flex-1 basis-0 flex-col gap-0.5 border-e border-b bg-background pb-0.5 outline-none focus-visible:inset-ring-2 focus-visible:inset-ring-brand-ring data-drop-target:inset-ring-2 data-drop-target:inset-ring-brand-ring",
              isWeekend && "bg-surface-sunken",
              isToday && "bg-brand-subtle",
            )}
            data-day={day}
            data-drop-target={day === over || undefined}
            data-outside={outside || undefined}
            data-slot="calendar-day"
            data-today={isToday || undefined}
            key={day}
            role="gridcell"
            tabIndex={day === tabDay ? 0 : -1}
          >
            <span
              className={cn(
                "flex shrink-0 items-start px-1.5 pt-1 text-xs tabular-nums",
                outside ? "text-muted-foreground" : "text-foreground",
                isToday && "font-semibold text-brand-text",
              )}
              style={{ height: NUMBER_HEIGHT }}
            >
              {dayLabel(day)}
            </span>
            {skeleton
              ? Array.from({ length: SKELETON_LINES[Number(day.slice(8)) % SKELETON_LINES.length] ?? 0 }, (_, line) => (
                  <Skeleton aria-hidden className="mx-0.5 h-5.5 shrink-0" key={line} />
                ))
              : null}
            {slotsOf(column, fit.visible, fit.more[column] ?? [], lines).map((slot, lane) => {
              if (slot.type === "chip") {
                const { segment } = slot;
                const { node } = segment.placed.row;
                return (
                  <DraggableChip
                    day={day}
                    key={node.id}
                    onClick={() => onOpenItem(node.id)}
                    segment={segment}
                    selected={node.id === openItem}
                    status={
                      segment.placed.row.shown_status
                        ? statuses.get(segment.placed.row.shown_status)
                        : undefined
                    }
                    style={barStyle(segment)}
                    today={today}
                    violations={violations.get(node.id)}
                  />
                );
              }
              if (slot.type === "more") {
                return (
                  <Button
                    className="mx-0.5 h-5.5 justify-start px-1.5 text-muted-foreground sm:h-5.5 sm:text-xs"
                    key={`more-${lane}`}
                    onClick={() => onOpenDay(day)}
                    size="xs"
                    variant="ghost"
                  >
                    +{slot.segments.length} more
                  </Button>
                );
              }
              return <div aria-hidden className="shrink-0" key={`space-${lane}`} style={{ height: CHIP_HEIGHT }} />;
            })}
          </div>
        );
      })}
    </div>
  );
}
