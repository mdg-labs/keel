import { LINE, ZONE } from "@/components/item-row/item-row";

/**
 * The zones of a list row (docs/design.md section 6.3), as one grid template that the column-name
 * line, the rows and the skeleton rows share, so that the zones line up across rows and groups.
 * Left to right: priority, key, kind, title (the rest), status, assignees, start date, due date.
 * The title shrinks first; the pane's own width (a container query on the scroller) hides the start
 * date zone below 52 rem, and the template follows.
 */
const NARROW = "grid-cols-[28px_80px_28px_minmax(0,1fr)_136px_64px_120px]";
const WIDE = "@min-[52rem]:grid-cols-[28px_80px_28px_minmax(0,1fr)_136px_64px_120px_120px]";

/** The grid-template classes of the list's zones, for `ItemRow`. */
export const ROW_TEMPLATE = `${NARROW} ${WIDE}`;

/** The grid every line of the list uses: 8 px between the zones, 12 px at the edges. */
export const LINE_GRID = `${LINE} ${ROW_TEMPLATE}`;

/** A skeleton row: 36 px high (the guide's row where it holds editors) with a hairline below. */
export const ROW = `${LINE_GRID} h-9 border-b`;

/** The display of a zone's cell. */
export { ZONE };

/** The display of the start date's cell: hidden where the template has no room for it. */
export const ZONE_START = "hidden min-w-0 items-center @min-[52rem]:flex";
