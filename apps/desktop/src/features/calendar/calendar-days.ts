import { addDays, utcDate } from "@/features/filters/ast";
import type { ItemRow_Serialize, LocalDate } from "@/lib/bindings.gen";

/** The two layouts of the calendar (docs/design.md section 6.11). */
export type Layout = "month" | "week";

type Parts = { year: number; month: number; day: number };

function partsOf(date: LocalDate): Parts {
  const [year, month, day] = date.split("-").map(Number) as [number, number, number];
  return { year, month, day };
}

const utc = (date: LocalDate): Date => utcDate(date);

/**
 * The UTC midnight of a year, a month index and a day, which may run over the month. `Date.UTC`
 * reads the years 0 to 99 as 1900 to 1999, so the year is set on its own.
 */
function utcOf(year: number, monthIndex: number, day: number): Date {
  const moved = new Date(0);
  moved.setUTCFullYear(year, monthIndex, day);
  return moved;
}

function fromUtc(date: Date): LocalDate {
  const pad = (n: number, width: number) => String(n).padStart(width, "0");
  return `${pad(date.getUTCFullYear(), 4)}-${pad(date.getUTCMonth() + 1, 2)}-${pad(date.getUTCDate(), 2)}`;
}

/** The weekday of a day, 0 for Sunday to 6 for Saturday. */
export function weekdayOf(date: LocalDate): number {
  return utc(date).getUTCDay();
}

/**
 * The first day of the week of `locale`, 0 for Sunday to 6 for Saturday: Monday when the platform
 * does not say (`Intl.Locale` week info).
 */
export function firstDayOfWeek(locale?: string): number {
  try {
    const info = new Intl.Locale(locale ?? new Intl.DateTimeFormat().resolvedOptions().locale) as
      | { getWeekInfo?: () => { firstDay?: number }; weekInfo?: { firstDay?: number } }
      | undefined;
    const day = info?.getWeekInfo?.().firstDay ?? info?.weekInfo?.firstDay;
    if (typeof day === "number" && day >= 1 && day <= 7) return day % 7;
  } catch {
    // An unknown locale has no week information: the week starts on Monday.
  }
  return 1;
}

/** The weekdays of the weekend of `locale`, 0 for Sunday to 6 for Saturday: Saturday and Sunday when the platform does not say. */
export function weekendDays(locale?: string): ReadonlySet<number> {
  try {
    const info = new Intl.Locale(locale ?? new Intl.DateTimeFormat().resolvedOptions().locale) as
      | { getWeekInfo?: () => { weekend?: number[] }; weekInfo?: { weekend?: number[] } }
      | undefined;
    const days = info?.getWeekInfo?.().weekend ?? info?.weekInfo?.weekend;
    if (Array.isArray(days) && days.length > 0) return new Set(days.map((day) => day % 7));
  } catch {
    // An unknown locale has no week information: the weekend is Saturday and Sunday.
  }
  return new Set([6, 0]);
}

/** The number of days from `from` to `to`, negative when `to` is the earlier day. */
export function daysBetween(from: LocalDate, to: LocalDate): number {
  return Math.round((utc(to).getTime() - utc(from).getTime()) / 86_400_000);
}

/** The first day of the week that holds `date`, for weeks that start on `first`. */
export function weekStart(date: LocalDate, first: number): LocalDate {
  return addDays(date, -((weekdayOf(date) - first + 7) % 7));
}

/** The last day of the week that holds `date`. */
export function weekEnd(date: LocalDate, first: number): LocalDate {
  return addDays(weekStart(date, first), 6);
}

/** The first day of the month that holds `date`. */
export function monthStart(date: LocalDate): LocalDate {
  const { year, month } = partsOf(date);
  return fromUtc(utcOf(year, month - 1, 1));
}

/** The last day of the month that holds `date`. */
export function monthEnd(date: LocalDate): LocalDate {
  const { year, month } = partsOf(date);
  return fromUtc(utcOf(year, month, 0));
}

/** The day `months` months from `date`, on the same day of the month or the last one of a shorter month. */
export function addMonths(date: LocalDate, months: number): LocalDate {
  const { year, month, day } = partsOf(date);
  const first = utcOf(year, month - 1 + months, 1);
  const last = utcOf(first.getUTCFullYear(), first.getUTCMonth() + 1, 0).getUTCDate();
  return fromUtc(utcOf(first.getUTCFullYear(), first.getUTCMonth(), Math.min(day, last)));
}

/** The shown range of a layout around `anchor`: whole weeks, the month layout's from the month's first week to its last. */
export type Range = { from: LocalDate; to: LocalDate; weeks: LocalDate[][] };

export function rangeOf(layout: Layout, anchor: LocalDate, first: number): Range {
  const from = weekStart(layout === "month" ? monthStart(anchor) : anchor, first);
  const to = weekEnd(layout === "month" ? monthEnd(anchor) : anchor, first);
  const weeks: LocalDate[][] = [];
  for (let start = from; start <= to; start = addDays(start, 7)) {
    weeks.push(Array.from({ length: 7 }, (_, offset) => addDays(start, offset)));
  }
  return { from, to, weeks };
}

/** The anchor a step of the layout away: a month, or a week. */
export function stepAnchor(layout: Layout, anchor: LocalDate, direction: -1 | 1): LocalDate {
  return layout === "month" ? addMonths(anchor, direction) : addDays(anchor, 7 * direction);
}

/** Whether `a` and `b` are in the same month. */
export function sameMonth(a: LocalDate, b: LocalDate): boolean {
  return a.slice(0, 7) === b.slice(0, 7);
}

const monthYear = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric", timeZone: "UTC" });
const monthName = new Intl.DateTimeFormat(undefined, { month: "long", timeZone: "UTC" });
const dayNumber = new Intl.DateTimeFormat(undefined, { day: "numeric", timeZone: "UTC" });
const fullDay = new Intl.DateTimeFormat(undefined, { dateStyle: "full", timeZone: "UTC" });
const yearNumber = new Intl.DateTimeFormat(undefined, { year: "numeric", timeZone: "UTC" });

/** The range as text: "December 2026" for a month, "14 to 20 December" for a week. */
export function rangeLabel(layout: Layout, anchor: LocalDate, first: number): string {
  if (layout === "month") return monthYear.format(utc(anchor));
  const { from, to } = rangeOf("week", anchor, first);
  const [start, end] = [utc(from), utc(to)];
  if (start.getUTCFullYear() !== end.getUTCFullYear()) {
    const named = (date: Date) =>
      `${dayNumber.format(date)} ${monthName.format(date)} ${yearNumber.format(date)}`;
    return `${named(start)} to ${named(end)}`;
  }
  if (start.getUTCMonth() !== end.getUTCMonth()) {
    return `${dayNumber.format(start)} ${monthName.format(start)} to ${dayNumber.format(end)} ${monthName.format(end)}`;
  }
  return `${dayNumber.format(start)} to ${dayNumber.format(end)} ${monthName.format(end)}`;
}

/** The number a day cell shows. */
export function dayLabel(date: LocalDate): string {
  return dayNumber.format(utc(date));
}

/** A day in full, for the name of a cell and the heading of a popover. */
export function fullDayLabel(date: LocalDate): string {
  return fullDay.format(utc(date));
}

const mediumDay = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" });

/** A day as short text with its year, for a toast and the live region. */
export function dayText(date: LocalDate): string {
  return mediumDay.format(utc(date));
}

const weekday = new Intl.DateTimeFormat(undefined, { weekday: "long", timeZone: "UTC" });

/** The name of a weekday of the locale, for the column headers. */
export function weekdayName(date: LocalDate): string {
  return weekday.format(utc(date));
}

/** The days an item is on: from its first date to its last; `null` for an item without a date. */
export type Span = { from: LocalDate; to: LocalDate };

export function spanOf(node: { start_date: LocalDate | null; due_date: LocalDate | null }): Span | null {
  const { start_date: start, due_date: due } = node;
  if (start === null && due === null) return null;
  if (start === null || due === null) return { from: (start ?? due) as LocalDate, to: (start ?? due) as LocalDate };
  return start <= due ? { from: start, to: due } : { from: due, to: start };
}

/** An item with the days it is on. */
export type Placed = { row: ItemRow_Serialize; span: Span };

/** The items of `rows` that are on at least one day of `from` to `to`, in the order of `rows`. */
export function placeItems(
  rows: readonly ItemRow_Serialize[],
  from: LocalDate,
  to: LocalDate,
): Placed[] {
  const placed: Placed[] = [];
  for (const row of rows) {
    const span = spanOf(row.node);
    if (span !== null && span.from <= to && span.to >= from) placed.push({ row, span });
  }
  return placed;
}

/** The items on `day`, in the order they are drawn in. */
export function itemsOn(placed: readonly Placed[], day: LocalDate): Placed[] {
  return placed.filter(({ span }) => span.from <= day && span.to >= day).sort(byPlace);
}

/** The order items are drawn in: the earlier start first, then the longer span, then the order they came in. */
function byPlace(a: Placed, b: Placed): number {
  if (a.span.from !== b.span.from) return a.span.from < b.span.from ? -1 : 1;
  if (a.span.to !== b.span.to) return a.span.to > b.span.to ? -1 : 1;
  return 0;
}

/** An item in one week: the columns it covers, the line it is on, and whether it goes on past either end of the week. */
export type Segment = {
  placed: Placed;
  column: number;
  length: number;
  lane: number;
  continuesBefore: boolean;
  continuesAfter: boolean;
};

/** The segments of the items in `week` (seven days), each on the first line that is free for all its days. */
export function layoutWeek(week: readonly LocalDate[], placed: readonly Placed[]): Segment[] {
  const first = week[0] as LocalDate;
  const last = week[6] as LocalDate;
  const lanes: boolean[][] = [];
  const segments: Segment[] = [];
  for (const item of [...placed].sort(byPlace)) {
    const { from, to } = item.span;
    if (from > last || to < first) continue;
    const column = from <= first ? 0 : week.indexOf(from);
    const end = to >= last ? 6 : week.indexOf(to);
    let lane = 0;
    while (lanes[lane]?.slice(column, end + 1).some(Boolean)) lane += 1;
    const taken = lanes[lane] ?? (lanes[lane] = Array.from({ length: 7 }, () => false));
    for (let day = column; day <= end; day += 1) taken[day] = true;
    segments.push({
      placed: item,
      column,
      length: end - column + 1,
      lane,
      continuesBefore: from < first,
      continuesAfter: to > last,
    });
  }
  return segments;
}

/** What a week of the month layout draws when only `capacity` lines fit under the day numbers. */
export type Fit = {
  visible: Segment[];
  /** For each of the seven days, the segments left out that are on it; the day shows "+N more" in place of its last line. */
  more: Segment[][];
};

/**
 * The segments that fit in `capacity` lines. A day with a segment below the last line gives up
 * its last line to "+N more", so a segment on that line or below, that is on such a day, is left
 * out whole; a left-out segment makes every day it is on show "+N more" too, and that can take the
 * last line from a segment that was kept, which is then left out as well.
 */
export function fitWeek(segments: readonly Segment[], capacity: number): Fit {
  const lines = Math.max(1, capacity);
  const daysOf = (segment: Segment) =>
    Array.from({ length: segment.length }, (_, offset) => segment.column + offset);
  const marked = new Set<number>(
    segments.filter((segment) => segment.lane >= lines).flatMap(daysOf),
  );
  const hidden = new Set<Segment>();
  for (let changed = true; changed; ) {
    changed = false;
    for (const segment of segments) {
      if (hidden.has(segment) || segment.lane < lines - 1) continue;
      const days = daysOf(segment);
      if (!days.some((day) => marked.has(day))) continue;
      hidden.add(segment);
      for (const day of days) marked.add(day);
      changed = true;
    }
  }
  return {
    visible: segments.filter((segment) => !hidden.has(segment)),
    more: Array.from({ length: 7 }, (_, day) =>
      [...hidden].filter((segment) => segment.column <= day && day < segment.column + segment.length),
    ),
  };
}

/** What a key of the calendar's days asks for. */
export type DayCommand =
  | "previous-day"
  | "next-day"
  | "previous-week"
  | "next-week"
  | "week-start"
  | "week-end"
  | "previous-period"
  | "next-period";

/** The day the focus goes to from `day` for a movement, in a layout whose weeks start on `first`. */
export function moveFrom(command: DayCommand, day: LocalDate, layout: Layout, first: number): LocalDate {
  switch (command) {
    case "previous-day":
      return addDays(day, -1);
    case "next-day":
      return addDays(day, 1);
    case "previous-week":
      return addDays(day, -7);
    case "next-week":
      return addDays(day, 7);
    case "week-start":
      return weekStart(day, first);
    case "week-end":
      return weekEnd(day, first);
    case "previous-period":
      return stepAnchor(layout, day, -1);
    case "next-period":
      return stepAnchor(layout, day, 1);
  }
}

/** Whether an item is past its due day and not finished. */
export function isOverdue(
  node: { due_date: LocalDate | null },
  category: string | undefined,
  today: LocalDate,
): boolean {
  return node.due_date !== null && node.due_date < today && category !== "done";
}
