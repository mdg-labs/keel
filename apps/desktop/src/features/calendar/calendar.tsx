import { CalendarIcon, FunnelXIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { type Condition, localToday } from "@/features/filters/ast";
import { useProjectDependencies } from "@/features/item-detail/dependencies/use-dependencies";
import { EmptyState, ErrorState, SKELETON_DELAY_MS } from "@/features/shell/states";
import type { LocalDate, NodeId, Status_Serialize } from "@/lib/bindings.gen";
import {
  firstDayOfWeek,
  itemsOn,
  type Layout,
  moveFrom,
  placeItems,
  rangeOf,
  stepAnchor,
  weekdayName,
  weekendDays,
} from "./calendar-days";
import { CalendarNav } from "./calendar-nav";
import { DayPopover } from "./day-popover";
import { CalendarDnd } from "./dnd/calendar-dnd";
import { withPending } from "./dnd/drop";
import { useReschedule } from "./dnd/use-reschedule";
import { useChipKeys, useDayKeys } from "./keyboard";
import { MonthGrid } from "./month-grid";
import { useCalendarItems } from "./use-calendar-items";
import { violationsOf } from "./violations";
import { WeekGrid } from "./week-grid";

const NO_CONDITIONS: readonly Condition[] = [];
const NO_STATUSES: ReadonlyMap<string, Status_Serialize> = new Map();
const NO_ITEMS: never[] = [];

/** Whether `active` has lasted `SKELETON_DELAY_MS`: what answers sooner never flashes a skeleton. */
function useElapsed(active: boolean): boolean {
  const [elapsed, setElapsed] = useState(false);
  useEffect(() => {
    if (!active) return;
    const timer = setTimeout(() => setElapsed(true), SKELETON_DELAY_MS);
    return () => {
      clearTimeout(timer);
      setElapsed(false);
    };
  }, [active]);
  return active && elapsed;
}

/**
 * A project's calendar (docs/design.md section 6.11): the items of the project with a date, on a
 * month or a week around `date`. What a click on a chip opens, the filter bar's conditions, the
 * range shown and what changes it are the caller's (the route keeps them in the URL); `onAnchor`
 * is asked to show another day, `null` for today, and `onLayout` to show the other layout. The
 * navigation row (`CalendarNav`) is the calendar's first element in every state: empty, loading and
 * failed too. `onTotal` is told how many items are drawn, or
 * `null` while that is not known. The days take the keyboard (`useDayKeys`), and the focus stays
 * on the day that was moved to when the range changes under it. A chip is dragged to another day,
 * and a span by either end, and takes Alt with the arrows (`CalendarDnd`, `useChipKeys`): each is
 * one `UpdateItem`, and the chip is drawn on the days the core has answered.
 */
export function Calendar({
  projectId,
  layout,
  date,
  conditions = NO_CONDITIONS,
  onClearFilters = () => {},
  openItem,
  onOpenItem,
  onAnchor,
  onLayout,
  onTotal,
  today,
}: {
  projectId: NodeId;
  layout: Layout;
  date: LocalDate;
  conditions?: readonly Condition[];
  onClearFilters?: () => void;
  openItem?: string;
  onOpenItem: (id: string) => void;
  onAnchor: (date: LocalDate | null) => void;
  onLayout: (layout: Layout) => void;
  onTotal?: (total: number | null) => void;
  /** The local calendar day that is today; the current one by default. */
  today?: LocalDate;
}) {
  const todayDay = today ?? localToday();
  const first = useMemo(() => firstDayOfWeek(), []);
  const weekend = useMemo(() => weekendDays(), []);
  const range = useMemo(() => rangeOf(layout, date, first), [layout, date, first]);
  const data = useCalendarItems(projectId, conditions, todayDay, range.from, range.to);
  // The marks of the dependencies that are violated, as the core last answered them: a mark is
  // never worked out from the dates drawn, which a change on its way may have moved.
  const dependencies = useProjectDependencies(projectId);
  const violations = useMemo(
    () => violationsOf(dependencies.data?.dependencies ?? []),
    [dependencies.data],
  );
  const rows = data.state === "ready" ? data.rows : null;
  // The items as the core last answered them, for what a drop or a key changes.
  const answered = useRef(rows);
  useEffect(() => {
    answered.current = rows;
  });
  const [announcement, setAnnouncement] = useState("");
  const rowOf = (id: string) => answered.current?.find((row) => row.node.id === id);
  const reschedule = useReschedule({ rowOf, announce: setAnnouncement });
  const shown = useMemo(
    () => (rows === null ? null : withPending(rows, reschedule.pending)),
    [rows, reschedule.pending],
  );
  const placed = useMemo(
    () => (shown === null ? NO_ITEMS : placeItems(shown, range.from, range.to)),
    [shown, range],
  );
  const pending = data.state === "pending";
  const skeleton = useElapsed(pending);

  const count = data.state === "ready" && !data.loading ? placed.length : null;
  useEffect(() => onTotal?.(count), [count, onTotal]);
  useEffect(() => () => onTotal?.(null), [onTotal]);

  const inRange = (day: LocalDate) => day >= range.from && day <= range.to;
  const [focusDay, setFocusDay] = useState<LocalDate>(date);
  const tabDay = [focusDay, todayDay, date].find(inRange) ?? range.from;
  const grid = useRef<HTMLDivElement>(null);
  const toFocus = useRef<LocalDate | null>(null);
  const [popoverDay, setPopoverDay] = useState<LocalDate | null>(null);

  // The day the keys moved to gets the focus once it is drawn: a move past the range shows another one first.
  useEffect(() => {
    const target = toFocus.current;
    if (target === null || !inRange(target)) return;
    const cell = grid.current?.querySelector<HTMLElement>(`[data-day="${target}"]`);
    if (!cell) return;
    toFocus.current = null;
    cell.focus();
  });

  function go(day: LocalDate) {
    toFocus.current = day;
    setFocusDay(day);
  }

  function openDay(day: LocalDate) {
    if (itemsOn(placed, day).length > 0) setPopoverDay(day);
  }

  const onKeyDown = useDayKeys((command, from) => {
    if (command === "open-day") {
      openDay(from);
      return;
    }
    const target = moveFrom(command, from, layout, first);
    if (command === "previous-period" || command === "next-period") {
      const next = stepAnchor(layout, date, command === "next-period" ? 1 : -1);
      const shown = rangeOf(layout, next, first);
      go(target >= shown.from && target <= shown.to ? target : next);
      onAnchor(next);
      return;
    }
    go(target);
    if (!inRange(target)) onAnchor(target);
  });

  const onChipKeys = useChipKeys((command, id) => void reschedule.byKey(command, id));

  const nav = <CalendarNav anchor={date} layout={layout} onAnchor={onAnchor} onLayout={onLayout} />;
  const refreshFailed =
    data.state === "ready" && data.stale ? (
      <div className="shrink-0 border-b px-3">
        <ErrorState
          error={data.stale.error}
          onRetry={data.stale.retry}
          title="The calendar could not be refreshed"
        />
      </div>
    ) : null;
  // The marks stay as the last read gave them, and the calendar says they may be out of date.
  const dependenciesFailed = dependencies.isError ? (
    <div className="shrink-0 border-b px-3">
      <ErrorState
        error={dependencies.error}
        onRetry={() => void dependencies.refetch()}
        title="The dependencies could not be loaded"
      />
    </div>
  ) : null;

  if (data.state === "error") {
    return (
      <>
        {nav}
        <ErrorState
          error={data.error}
          onRetry={data.retry}
          size="view"
          title="The calendar could not be loaded"
        />
      </>
    );
  }
  if (data.state === "ready" && data.empty === "none") {
    return (
      <>
        {nav}
        {refreshFailed}
        <EmptyState
          description="Give an item a start or a due date to see it here."
          icon={CalendarIcon}
          title="No dated items"
        />
      </>
    );
  }
  if (data.state === "ready" && data.empty === "filtered") {
    return (
      <>
        {nav}
        {refreshFailed}
        <EmptyState
          action={
            <Button onClick={onClearFilters} size="sm" variant="outline">
              Clear filters
            </Button>
          }
          icon={FunnelXIcon}
          title="Nothing matches the filter"
        />
      </>
    );
  }

  const statuses = data.state === "ready" ? data.statuses : NO_STATUSES;
  const shared = {
    range,
    placed,
    statuses,
    today: todayDay,
    weekend,
    openItem,
    tabDay,
    skeleton,
    violations,
    onOpenItem,
    onOpenDay: openDay,
  };
  return (
    <>
      {nav}
      {refreshFailed}
      {dependenciesFailed}
      <CalendarDnd
        pending={reschedule.pending}
        rowOf={rowOf}
        send={reschedule.send}
        today={todayDay}
        unconfirmed={reschedule.unconfirmed}
      >
        <div
          aria-busy={pending || undefined}
          aria-label="Calendar"
          className="flex min-h-0 flex-1 flex-col overflow-y-auto"
          onFocus={(event) => {
            const day = (event.target as HTMLElement).closest<HTMLElement>("[data-day]")?.dataset.day;
            if (day) setFocusDay(day);
          }}
          onKeyDown={(event) => {
            onKeyDown(event);
            onChipKeys(event);
          }}
          ref={grid}
          role="grid"
        >
          <div
            className="sticky top-0 z-20 grid h-7 shrink-0 grid-cols-7 border-b bg-background"
            role="row"
          >
            {(range.weeks[0] ?? []).map((day) => (
              <div
                className="flex min-w-0 items-center px-1.5 text-muted-foreground text-xs"
                key={day}
                role="columnheader"
              >
                <span className="truncate">{weekdayName(day)}</span>
              </div>
            ))}
          </div>
          {layout === "month" ? (
            <MonthGrid anchor={date} {...shared} />
          ) : (
            <WeekGrid {...shared} />
          )}
        </div>
      </CalendarDnd>
      <div aria-atomic="true" aria-live="polite" className="sr-only" data-testid="calendar-announcer">
        {announcement}
      </div>
      {skeleton ? (
        <p className="sr-only" role="status">
          Loading calendar
        </p>
      ) : null}
      <DayPopover
        day={popoverDay}
        onClose={() => setPopoverDay(null)}
        onOpenItem={onOpenItem}
        openItem={openItem}
        placed={placed}
        statuses={statuses}
      />
    </>
  );
}
