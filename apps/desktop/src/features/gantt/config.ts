import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { TriangleAlertIcon } from "lucide-react";
import { KindIcon } from "@/components/marks";
import type { GridColumn, GanttStatic } from "dhtmlx-gantt";
import type { LocalDate } from "@/lib/bindings.gen";
import { formatAbsoluteDate, formatRelativeDate } from "@/lib/relative-date";
import type { GanttItem } from "./data";
import type { GanttScale } from "./gantt-search";
import type { GanttLink } from "./links";

/** The sizes of docs/design.md section 6.12, in pixels. */
export const ROW_HEIGHT = 32;
export const BAR_HEIGHT = 22;
export const HEADER_HEIGHT = 28;

/** The width of the pane below which the grid drops its key column, and then its start column. */
export const KEY_COLUMN_MIN_PANE = 900;
export const START_COLUMN_MIN_PANE = 820;

/** The class of the warning mark of a violated dependency in a row, which the mount gives a tooltip. */
export const VIOLATION_MARK = "keel-violation";

/** What the chart's own tasks carry besides what DHTMLX reads. */
export type KeelFields = { keel: GanttItem };

/** What the chart's own links carry besides what DHTMLX reads. */
export type KeelLinkFields = { keel: GanttLink };

const escapes: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

/** Text for a template, whose result DHTMLX inserts as HTML. */
export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (character) => escapes[character] as string);
}

/** A date-only value as the calendar day it names in any time zone, written as in the list. */
export function formatDay(day: LocalDate): string {
  return formatAbsoluteDate(day);
}

/**
 * The day the grid's dates are shown relative to: the view's today, which the mount keeps; none
 * before the first drawing, when the dates are written in full.
 */
export type TodayOf = () => LocalDate | null;

function dateCell(day: LocalDate | null, today: LocalDate | null, overdue = false): string {
  if (day === null) return '<span class="keel-none">&mdash;</span>';
  const label = today === null ? formatDay(day) : formatRelativeDate(day, today);
  const text = `<time datetime="${escapeHtml(day)}" title="${escapeHtml(formatDay(day))}">${escapeHtml(label)}</time>`;
  return overdue ? `<span class="keel-overdue">${text}</span>` : text;
}

const kindIcons = new Map<GanttItem["kind"], string>();

/** The kind icon of docs/design.md section 5.5, drawn by the mark itself, as markup. */
function kindIcon(kind: GanttItem["kind"]): string {
  let markup = kindIcons.get(kind);
  if (markup === undefined) {
    markup = renderToStaticMarkup(createElement(KindIcon, { kind }));
    kindIcons.set(kind, markup);
  }
  return markup;
}

const itemOf = (task: unknown) => (task as KeelFields).keel;

/**
 * The 12 px warning icon of a row whose item starts before the due day of what it depends on
 * (docs/design.md section 6.12), named by its texts; empty for an item with no violated dependency.
 */
function violationMark(item: GanttItem): string {
  if (item.violations.length === 0) return "";
  return renderToStaticMarkup(
    createElement(TriangleAlertIcon, {
      "aria-label": item.violations.join(", "),
      className: VIOLATION_MARK,
      role: "img",
      size: 12,
    }),
  );
}

/** The width of the grid for a pane of `width` pixels: it narrows with each column it drops, and the timeline takes the rest. */
export function gridWidthFor(width: number): number {
  if (width >= KEY_COLUMN_MIN_PANE) return 520;
  if (width >= START_COLUMN_MIN_PANE) return 440;
  return 340;
}

/** The grid's columns for a pane of `width` pixels: key, title, start and due. */
export function columnsFor(width: number, todayOf: TodayOf): GridColumn[] {
  const columns: GridColumn[] = [];
  if (width >= KEY_COLUMN_MIN_PANE) {
    columns.push({
      name: "key",
      label: "Key",
      width: 72,
      template: (task: unknown) => {
        const item = itemOf(task);
        return `<span class="keel-key">${escapeHtml(item.key)}</span>${violationMark(item)}`;
      },
    });
  }
  columns.push({
    name: "text",
    label: "Title",
    tree: true,
    width: "*",
    min_width: 160,
    template: (task: unknown) => {
      const item = itemOf(task);
      // The mark stands next to the key; a pane too narrow for the key column keeps it by the title.
      const mark = width >= KEY_COLUMN_MIN_PANE ? "" : violationMark(item);
      return `<span class="keel-kind">${kindIcon(item.kind)}</span><span class="keel-title">${escapeHtml(item.title)}</span>${mark}`;
    },
  });
  if (width >= START_COLUMN_MIN_PANE) {
    columns.push({
      name: "start",
      label: "Start",
      width: 104,
      template: (task: unknown) => dateCell(itemOf(task).start, todayOf()),
    });
  }
  columns.push({
    name: "due",
    label: "Due",
    width: 104,
    template: (task: unknown) => {
      const item = itemOf(task);
      return dateCell(item.due, todayOf(), item.overdue);
    },
  });
  return columns;
}

const dayLabel = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const monthLabel = new Intl.DateTimeFormat(undefined, { month: "short", year: "numeric" });

type ScaleSetting = { unit: "day" | "week" | "month"; width: number; format: (date: Date) => string };

/** The one line of the timeline's header for each scale, and the width of its cells. */
export const SCALES: Readonly<Record<GanttScale, ScaleSetting>> = {
  day: { unit: "day", width: 48, format: (date) => dayLabel.format(date) },
  week: { unit: "week", width: 72, format: (date) => dayLabel.format(date) },
  month: { unit: "month", width: 88, format: (date) => monthLabel.format(date) },
};

/** Puts `scale` on the chart; the caller draws it again. */
export function applyScale(g: GanttStatic, scale: GanttScale): void {
  const setting = SCALES[scale];
  g.config.scales = [{ unit: setting.unit, step: 1, format: setting.format }];
  g.config.min_column_width = setting.width;
  // A bar snaps to the scale's unit when it is dragged, which is a week or a month on those scales;
  // an edit is in whole days, so only the day scale lets the library snap, the others are rounded
  // to the nearest day when the drop is read.
  g.config.round_dnd_dates = scale === "day";
}

/**
 * Everything of the chart that does not depend on the data: sizes, the tree, the templates and
 * the edit paths (docs/design.md section 6.12, ADR-0010). A bar can be moved and resized, a row
 * dropped and a link dragged from the end of a bar to the start of another, once the mount makes
 * the chart editable (it starts read-only, as a read-only workspace stays); a bar's progress, the
 * lightbox and inline editors are closed outright. The events that route or veto an edit are
 * attached by the mount.
 */
export function configure(g: GanttStatic, paneWidth: number, todayOf: TodayOf): void {
  const { config, templates } = g;
  config.readonly = true;
  config.details_on_dblclick = false;
  config.details_on_create = false;
  config.drag_move = true;
  config.drag_resize = true;
  config.drag_progress = false;
  config.drag_links = true;
  // Rows are dragged to any place of the tree, with a marker: nothing moves until the core has said so.
  config.order_branch = "marker";
  config.order_branch_free = true;
  config.show_progress = false;
  config.show_links = true;
  config.show_errors = false;
  config.show_unscheduled = true;
  config.open_tree_initially = true;
  config.fit_tasks = true;
  config.row_height = ROW_HEIGHT;
  config.bar_height = BAR_HEIGHT;
  config.scale_height = HEADER_HEIGHT;
  config.grid_width = gridWidthFor(paneWidth);
  config.columns = columnsFor(paneWidth, todayOf);

  templates.task_text = () => "";
  templates.task_class = (_start: Date, _end: Date, task: unknown) => {
    const { category } = itemOf(task);
    return `keel-bar keel-bar-${category ?? "todo"}`;
  };
  // A link is a finish-to-start dependency; one that is kept is `keel-link`, one that is violated
  // (the successor starts on or before the predecessor's due day) also `keel-link-violated`.
  templates.link_class = (link: unknown) =>
    (link as KeelLinkFields).keel?.violated ? "keel-link keel-link-violated" : "keel-link";
  // What the box that follows the pointer says while a link is dragged. The library's own text
  // puts the titles of the items into the page unescaped.
  templates.drag_link = (from: string | number, fromStart: boolean, to: string | number, toStart: boolean) => {
    const end = (id: string | number, start: boolean) =>
      g.isTaskExists(id) ? `${escapeHtml(itemOf(g.getTask(id)).key)} ${start ? "starts" : "finishes"}` : "";
    return to === null || to === undefined ? end(from, fromStart) : `${end(from, fromStart)}, then ${end(to, toStart)}`;
  };
  templates.tooltip_text = (_start: Date, _end: Date, task: unknown) => {
    const item = itemOf(task);
    const dates = [item.start, item.due].filter((day): day is LocalDate => day !== null);
    const when = [...new Set(dates)].map(formatDay).join(" \u2013 ");
    return `<span class="keel-tip-key">${escapeHtml(item.key)}</span> ${escapeHtml(item.title)}<br>${escapeHtml(when)}`;
  };
}
