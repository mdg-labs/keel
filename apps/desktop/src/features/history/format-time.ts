export type TimeFormatOptions = { locale?: string; timeZone?: string };

/**
 * Whether JavaScript can represent the time: a stored timestamp is any 64-bit integer, and a date
 * outside the range of `Date` throws when it is formatted.
 */
export function isRepresentableTime(ts: number): boolean {
  return Number.isFinite(new Date(ts).getTime());
}

/**
 * A timestamp (UTC milliseconds, Q11) as date and time in the viewer's time zone. History entries
 * and the activity feed show their time through this one function.
 */
export function formatTimestamp(ts: number, options: TimeFormatOptions = {}): string {
  return new Intl.DateTimeFormat(options.locale, {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: options.timeZone,
  }).format(new Date(ts));
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/**
 * How long ago a timestamp is, in the shortest words (docs/design.md section 9): "just now",
 * "5 min ago", "2 h ago" and "3 days ago" within a week, the date and time beyond. A time ahead
 * of `now` (a clock that differs from the author's) reads "just now".
 */
export function formatRelative(ts: number, now: number = Date.now(), options: TimeFormatOptions = {}): string {
  const elapsed = now - ts;
  if (elapsed < MINUTE) return "just now";
  if (elapsed < HOUR) return `${Math.floor(elapsed / MINUTE)} min ago`;
  if (elapsed < DAY) return `${Math.floor(elapsed / HOUR)} h ago`;
  if (elapsed < 7 * DAY) {
    const days = Math.floor(elapsed / DAY);
    return days === 1 ? "1 day ago" : `${days} days ago`;
  }
  return formatTimestamp(ts, options);
}

const LOCAL_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/**
 * A date-only value (`YYYY-MM-DD`) as a date. It has no time zone, so it is formatted as the same
 * calendar day in every zone; text that is not a date is returned as it is.
 */
export function formatLocalDate(text: string, locale?: string): string {
  const parts = LOCAL_DATE.exec(text);
  if (!parts) return text;
  const at = Date.UTC(Number(parts[1]), Number(parts[2]) - 1, Number(parts[3]));
  if (Number.isNaN(at) || new Date(at).toISOString().slice(0, 10) !== text) return text;
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" }).format(at);
}
