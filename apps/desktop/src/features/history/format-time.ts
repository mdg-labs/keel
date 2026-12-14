export type TimeFormatOptions = { locale?: string; timeZone?: string };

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
