/**
 * The zones of a list row (docs/design.md section 6.3), as one grid template that the column-name
 * line, the rows and the skeleton rows share, so that the zones line up across rows and groups.
 * Left to right: priority, key, kind, title (the rest), status, assignees, start date, due date.
 * The title shrinks first; the pane's own width (a container query on the scroller) hides the start
 * date zone below 52 rem, and the template follows.
 */
const NARROW = "grid-cols-[28px_80px_28px_minmax(0,1fr)_136px_64px_120px]";
const WIDE = "@min-[52rem]:grid-cols-[28px_80px_28px_minmax(0,1fr)_136px_64px_120px_120px]";

/** The grid every line of the list uses: 8 px between the zones, 12 px at the edges. */
export const LINE_GRID = `grid ${NARROW} ${WIDE} items-center gap-x-2 px-3`;

/** A row of an item: 36 px high (the guide's row where it holds editors) with a hairline below. */
export const ROW = `${LINE_GRID} h-9 border-b`;

/** The inset 2 px brand ring a row shows while the keyboard focus is in it (the guide's "keyboard focus"). */
export const ROW_FOCUS =
  "has-[[data-row-focus]:focus-visible]:ring-2 has-[[data-row-focus]:focus-visible]:ring-ring has-[[data-row-focus]:focus-visible]:ring-inset";

/** The display of a zone's cell: the start date's is hidden where the template has no room for it. */
export const ZONE = "flex min-w-0 items-center";
export const ZONE_START = "hidden min-w-0 items-center @min-[52rem]:flex";
