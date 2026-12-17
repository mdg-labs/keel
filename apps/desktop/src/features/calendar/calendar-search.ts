import { isLocalDate } from "@/features/filters/ast";
import { parseViewSearch, type ViewSearch } from "@/features/views/view-state";
import type { LocalDate } from "@/lib/bindings.gen";
import type { Layout } from "./calendar-days";

/**
 * The search parameters of the calendar route: those of the list and the board (the filter, the
 * open item, the open saved view) and, for the calendar, `layout` (the month layout is the one
 * left out) and `date`, a day of the range that is shown (today when it is left out).
 */
export type CalendarSearch = ViewSearch & { layout?: "week"; date?: LocalDate };

export function parseCalendarSearch(search: Record<string, unknown>): CalendarSearch {
  return {
    ...parseViewSearch(search),
    layout: search.layout === "week" ? "week" : undefined,
    date: isLocalDate(search.date) ? search.date : undefined,
  };
}

/** What the URL says is shown: a layout around a day. */
export type CalendarState = { layout: Layout; date: LocalDate };

export function calendarState(search: CalendarSearch, today: LocalDate): CalendarState {
  return { layout: search.layout ?? "month", date: search.date ?? today };
}

/** The parameters that show `layout` around `date`; both are left out where they are what the URL means without them. */
export function searchOfCalendar(
  layout: Layout,
  date: LocalDate | null,
): Pick<CalendarSearch, "layout" | "date"> {
  return { layout: layout === "week" ? "week" : undefined, date: date ?? undefined };
}
