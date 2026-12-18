import type { LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import type { Placed, Range } from "./calendar-days";
import type { Violations } from "./violations";
import { WeekRow } from "./week-row";

/**
 * The week layout (docs/design.md section 6.11): one row of seven day columns that is as tall as the
 * pane or as its tallest day, so the calendar scrolls when a day has more chips than the pane has
 * room for. It never truncates a day.
 */
export function WeekGrid({
  range,
  placed,
  statuses,
  today,
  weekend,
  openItem,
  tabDay,
  skeleton,
  violations,
  onOpenItem,
  onOpenDay,
}: {
  range: Range;
  placed: readonly Placed[];
  statuses: ReadonlyMap<string, Status_Serialize>;
  today: LocalDate;
  weekend: ReadonlySet<number>;
  openItem: string | undefined;
  tabDay: LocalDate;
  skeleton: boolean;
  violations: Violations;
  onOpenItem: (id: string) => void;
  onOpenDay: (day: LocalDate) => void;
}) {
  return (
    <div className="flex flex-1 flex-col" data-slot="calendar-week">
      <WeekRow
        capacity={null}
        className="grow shrink-0"
        month={null}
        onOpenDay={onOpenDay}
        onOpenItem={onOpenItem}
        openItem={openItem}
        placed={placed}
        skeleton={skeleton}
        statuses={statuses}
        tabDay={tabDay}
        today={today}
        violations={violations}
        week={range.weeks[0] as LocalDate[]}
        weekend={weekend}
      />
    </div>
  );
}
