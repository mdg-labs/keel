import { useLayoutEffect, useRef, useState } from "react";
import type { LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import type { Placed, Range } from "./calendar-days";
import type { Violations } from "./violations";
import { CHIP_HEIGHT, LINE_GAP, NUMBER_HEIGHT, WeekRow } from "./week-row";

/** The least height of a week of the month layout, under which the grid scrolls instead of shrinking it. */
const MIN_ROW_HEIGHT = 96;

/** The space under the lines of a day cell: the cell's bottom padding and hairline. */
const CELL_BOTTOM = 3;

/**
 * How many lines of chips fit under the day number of a row of the month layout: the row's own
 * height is what the grid gives it, so it is read from the row and read again when it changes.
 */
function useCapacity() {
  const row = useRef<HTMLDivElement>(null);
  const [capacity, setCapacity] = useState(3);
  useLayoutEffect(() => {
    const element = row.current;
    if (!element) return;
    const measure = () => {
      const room = element.clientHeight - NUMBER_HEIGHT - LINE_GAP - CELL_BOTTOM;
      setCapacity(Math.max(1, Math.floor((room + LINE_GAP) / (CHIP_HEIGHT + LINE_GAP))));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [row, capacity] as const;
}

function MonthRow(props: Omit<Parameters<typeof WeekRow>[0], "capacity" | "ref" | "month"> & { month: LocalDate }) {
  const [ref, capacity] = useCapacity();
  return <WeekRow {...props} capacity={capacity} ref={ref} />;
}

/**
 * The month layout (docs/design.md section 6.11): whole weeks, one under the other, that share the
 * height of the pane; they are never lower than `MIN_ROW_HEIGHT`, and the calendar scrolls when
 * they would be. A day cell shows as many chips as fit, then "+N more".
 */
export function MonthGrid({
  range,
  anchor,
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
  anchor: LocalDate;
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
    <div
      className="grid flex-1"
      data-slot="calendar-month"
      style={{
        gridTemplateRows: `repeat(${range.weeks.length}, minmax(${MIN_ROW_HEIGHT}px, 1fr))`,
        minHeight: range.weeks.length * MIN_ROW_HEIGHT,
      }}
    >
      {range.weeks.map((week) => (
        <MonthRow
          key={week[0]}
          month={anchor}
          onOpenDay={onOpenDay}
          onOpenItem={onOpenItem}
          openItem={openItem}
          placed={placed}
          skeleton={skeleton}
          statuses={statuses}
          tabDay={tabDay}
          today={today}
          violations={violations}
          week={week}
          weekend={weekend}
        />
      ))}
    </div>
  );
}
