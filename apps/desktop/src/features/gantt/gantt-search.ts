import { parseViewSearch, type ViewSearch } from "@/features/views/view-state";

/** The scales of the timeline (docs/design.md section 6.12). */
export type GanttScale = "day" | "week" | "month";

/**
 * The search parameters of the Gantt route: those of the list, the board and the calendar (the
 * filter, the open item, the open saved view) and `scale`, which is left out for the week scale.
 */
export type GanttSearch = ViewSearch & { scale?: "day" | "month" };

export function parseGanttSearch(search: Record<string, unknown>): GanttSearch {
  return {
    ...parseViewSearch(search),
    scale: search.scale === "day" || search.scale === "month" ? search.scale : undefined,
  };
}

/** The scale the URL says the timeline has. */
export function scaleOf(search: GanttSearch): GanttScale {
  return search.scale ?? "week";
}

/** The parameter that shows `scale`: none for the one the URL means without it. */
export function searchOfScale(scale: GanttScale): Pick<GanttSearch, "scale"> {
  return { scale: scale === "week" ? undefined : scale };
}
