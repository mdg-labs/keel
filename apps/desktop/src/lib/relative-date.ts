import type { LocalDate } from "@/lib/bindings.gen";

const LOCAL_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;
const DAY_MS = 86_400_000;

/** How many days either side of the reference day a date is still written as a distance. */
export const RELATIVE_DAYS = 7;

/** The UTC midnight of a date-only value; null when it is not a real calendar day (years 0001 to 9999). */
function dayStart(value: string): number | null {
  const match = LOCAL_DATE.exec(value);
  if (!match) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  if (year < 1) return null;
  // `Date.UTC` reads the years 0 to 99 as 1900 to 1999, so the year is set on its own.
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  const valid =
    date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
  return valid ? date.getTime() : null;
}

/** A date-only value as the calendar day it names in any time zone (open question Q11); text that is not a date is returned as it is. */
export function formatAbsoluteDate(value: LocalDate, locale?: string): string {
  const at = dayStart(value);
  if (at === null) return value;
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" }).format(at);
}

/** The days from `today` to `date`, negative for a day in the past; null when either is not a date. */
export function daysFrom(today: LocalDate, date: LocalDate): number | null {
  const from = dayStart(today);
  const to = dayStart(date);
  return from === null || to === null ? null : Math.round((to - from) / DAY_MS);
}

/**
 * A date-only value for a reader on `today` (docs/design.md section 9): "Today", "Tomorrow",
 * "Yesterday", "in 3 days" and "3 days ago" within seven days either way, the absolute date
 * beyond. When `today` is not a date the absolute date is shown.
 */
export function formatRelativeDate(value: LocalDate, today: LocalDate, locale?: string): string {
  const days = daysFrom(today, value);
  if (days === null || Math.abs(days) > RELATIVE_DAYS) return formatAbsoluteDate(value, locale);
  if (days === 0) return "Today";
  if (days === 1) return "Tomorrow";
  if (days === -1) return "Yesterday";
  return days > 0 ? `in ${days} days` : `${-days} days ago`;
}
