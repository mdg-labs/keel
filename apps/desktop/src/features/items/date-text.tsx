import type { LocalDate } from "@/lib/bindings.gen";
import { formatAbsoluteDate, formatRelativeDate } from "@/lib/relative-date";

/**
 * A date-only value (open question Q11) for a reader on `today`: relative within a week and
 * absolute beyond (docs/design.md section 9), with the exact date on hover.
 */
export function DateText({
  date,
  today,
  className,
}: {
  date: LocalDate;
  today: LocalDate;
  className?: string;
}) {
  return (
    <time className={className} dateTime={date} title={formatAbsoluteDate(date)}>
      {formatRelativeDate(date, today)}
    </time>
  );
}
