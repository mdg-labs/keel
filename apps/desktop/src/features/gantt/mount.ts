import { Gantt, type GanttStatic, type Task } from "dhtmlx-gantt";
import "dhtmlx-gantt/codebase/dhtmlxgantt.css";
import { KEYMAP } from "@/features/commands/keymap";
import { stepOf } from "@/features/commands/shortcuts";
import type { LocalDate } from "@/lib/bindings.gen";
import {
  applyScale,
  columnsFor,
  configure,
  gridWidthFor,
  KEY_COLUMN_MIN_PANE,
  type KeelFields,
  ROW_HEIGHT,
  START_COLUMN_MIN_PANE,
} from "./config";
import { addDays } from "@/features/filters/ast";
import { dateOf, dayOf, daysBetween, extentOf, type GanttItem, lengthOf, sameItem, spanOf } from "./data";
import type { DateDrag, DateKey, GanttEdits } from "./edits";
import type { GanttScale } from "./gantt-search";
import "./gantt-theme.css";

/**
 * Events of DHTMLX Gantt 10.1.1 that every edit of the data passes through, and that are vetoed
 * whatever causes them (ADR-0010): a row's height dragged, the lightbox, a link made, changed or
 * removed, undo and redo, and the plugins' automatic changes. A drag of a link or of a bar's
 * progress never starts (`drag_links` and `drag_progress` are off, and `onBeforeTaskDrag` refuses
 * their modes).
 */
export const VETOED_ALWAYS = [
  "onBeforeRowResize",
  "onBeforeRowResizeEnd",
  "onBeforeLightbox",
  "onBeforeLinkAdd",
  "onBeforeLinkUpdate",
  "onBeforeLinkDelete",
  "onBeforeUndo",
  "onBeforeRedo",
  "onBeforeUndoStack",
  "onBeforeRedoStack",
  "onBeforeWBSOperation",
  "onBeforeAutoSchedule",
  "onBeforeAutoScheduleConflictResolve",
  "onBeforeTaskAutoSchedule",
  "onBeforeContextMenu",
  "onLinkDblClick",
  "onTaskDblClick",
] as const;

/**
 * The events of the three edits that are sent to the core, which the view answers itself: each
 * starts only while an edit may (a writable workspace, none on its way), vetoes the library's own
 * change of the data, and sends a command whose answer is written back. A bar dragged or resized
 * ends in `onBeforeTaskChanged`, a row dropped in `onBeforeRowDragEnd`; `onBeforeTaskDrag` lets
 * only those two kinds of drag start.
 */
export const ROUTED = ["onBeforeTaskDrag", "onBeforeTaskChanged", "onBeforeRowDragEnd"] as const;

/** Events of the writes the view itself makes from what the core answered: only those pass. */
export const VETOED_UNLESS_OURS = [
  "onBeforeTaskAdd",
  "onBeforeTaskUpdate",
  "onBeforeTaskDelete",
  "onBeforeTaskMove",
] as const;

/** Cancelable events that draw, load or select and change no data. */
export const NOT_EDITS = [
  "onBeforeBranchLoading",
  // The rows are dragged in `order_branch: "marker"` mode, which moves a marker and no data.
  "onBeforeRowDragMove",
  "onBeforeCollapse",
  "onBeforeExpand",
  "onBeforeLinkDisplay",
  "onBeforeRollupTaskDisplay",
  "onBeforeSplitTaskDisplay",
  "onBeforeTaskDisplay",
  "onBeforeTaskSelected",
] as const;

/** `onBefore…` events of `GanttEventCallback` that the library declares without a result: they cannot veto anything, and they announce a draw, a parse or a selection. */
export const NOT_CANCELABLE = [
  "onBeforeBatchUpdate",
  "onBeforeDataRender",
  "onBeforeGanttReady",
  "onBeforeGanttRender",
  "onBeforeMultiSelect",
  "onBeforeParse",
  "onBeforeTaskMultiSelect",
] as const;

/**
 * `onBefore…` events of the library's other event interfaces, by interface. None is reachable
 * with Keel's configuration: the datastores of the tasks and links are written only through the
 * methods of the chart, whose own events are listed above and vetoed, and Keel's code never
 * calls the stores; and inline editors need an `editor` on a column, which no column has.
 */
export const NOT_REACHABLE = {
  DatastoreEvents: [
    "onBeforeParse",
    "onBeforeUpdate",
    "onBeforeDelete",
    "onBeforeAdd",
    "onBeforeRefreshItem",
    "onBeforeRefreshAll",
    "onBeforeIdChange",
    "onBeforeStoreUpdate",
    "onBeforeFilter",
    "onBeforeSelect",
  ],
  TreeDatastoreEvents: ["onBeforeItemMove"],
  InlineEditorEvents: ["onBeforeEditStart", "onBeforeSave"],
} as const;

const COMMANDS: ReadonlyMap<string, GanttCommand> = new Map(
  KEYMAP.filter((binding) => binding.scope === "gantt").flatMap((binding) =>
    binding.keys.map((keys): [string, GanttCommand] => [
      keys,
      binding.id.slice("gantt:".length) as GanttCommand,
    ]),
  ),
);

/** What a key of the keymap's `gantt` scope asks of the row that has the focus. */
export type GanttCommand =
  | "next-row"
  | "previous-row"
  | "first-row"
  | "last-row"
  | "open"
  | DateKey;

const DATE_KEYS: ReadonlySet<string> = new Set<DateKey>([
  "move-earlier",
  "move-later",
  "due-earlier",
  "due-later",
]);

const ROW = ".gantt_grid_data .gantt_row[data-task-id]";

export type MountOptions = {
  /** The width of the pane, which decides the grid's columns. */
  paneWidth: number;
  scale: GanttScale;
  /** A click on a row or a bar, or Enter on a row: open the item. */
  onOpen: (id: string) => void;
  /** What the edits the chart offers are sent to; none, and every one of them is vetoed. */
  edits?: GanttEdits;
};

/** What the React side asks of the chart it mounted. */
export type GanttHandle = {
  /** The library's instance, which the tests look inside; nothing else reads or writes it. */
  instance: GanttStatic;
  /** Shows `items`, keeping scroll, selection and the rows that are open. */
  sync: (items: readonly GanttItem[], today: LocalDate) => void;
  setScale: (scale: GanttScale) => void;
  scrollToToday: (today: LocalDate) => void;
  /** Marks the row of the item whose panel is open; `null` for none. */
  select: (id: string | null) => void;
  resize: (paneWidth: number) => void;
  /** Turns the handles of the bars and the dragging of rows on (a writable workspace) or off (a read-only one). */
  setEditable: (editable: boolean) => void;
  /** Gives the keyboard focus to the row of `id`, if it is there. */
  focusRow: (id: string) => boolean;
  destroy: () => void;
};

type TaskOf = Task & KeelFields;

function taskOf(item: GanttItem): Partial<TaskOf> & { id: string } {
  const span = spanOf(item);
  const task: Partial<TaskOf> & { id: string } = {
    id: item.id,
    text: item.title,
    keel: item,
  };
  if (span === null) {
    task.unscheduled = true;
    task.start_date = undefined;
    task.end_date = undefined;
    task.duration = undefined;
  } else {
    task.unscheduled = false;
    task.start_date = dateOf(span.first);
    task.end_date = dateOf(span.last, 1);
    task.duration = lengthOf(span);
  }
  return task;
}

/**
 * Mounts a DHTMLX Gantt chart in `root`: one instance per mount, destroyed by `destroy`. The data
 * is the core's alone, so nothing the chart could change by itself is allowed to (ADR-0010).
 */
export function mountGantt(root: HTMLElement, options: MountOptions): GanttHandle {
  const g: GanttStatic = Gantt.getGanttInstance();
  // True while the view writes what the core answered, so that its own writes pass the vetoes.
  let ours = false;
  let columnSet = columnSetOf(options.paneWidth);
  let shown = new Map<string, GanttItem>();
  let synced = false;
  let scale = options.scale;
  let rangeFrom: Date | null = null;
  let rangeTo: Date | null = null;
  let stop: string | null = null;
  let selected: string | null = null;
  // Whether the chart takes the edits it routes: false in a read-only workspace.
  let editable = false;
  // True from the start of a drag until it has been sent and put on the chart: what the core
  // answers meanwhile is kept in `latest` and shown after it, so a drag never runs under a redraw.
  let dragging = false;
  let latest: { items: readonly GanttItem[]; today: LocalDate } | null = null;
  let destroyed = false;
  const cleanups: (() => void)[] = [];

  try {
    g.plugins({ tooltip: true });
    configure(g, options.paneWidth);
    applyScale(g, options.scale);

    const on = (name: string, handler: (...args: never[]) => unknown) =>
      (g.attachEvent as unknown as (name: string, handler: (...args: never[]) => unknown) => string).call(g, name, handler);
    for (const name of VETOED_ALWAYS) on(name, () => false);
    for (const name of VETOED_UNLESS_OURS) on(name, () => ours);

    const { edits } = options;

    /**
     * Ends a drag that was vetoed and sent: in a microtask, before the frame is painted, the chart
     * shows what the drop asked for (`preview`, none when nothing was sent), because the veto
     * has put the pre-drag position back and painting it for a moment would flash it.
     */
    const finishDrag = (preview: readonly GanttItem[] | null) => {
      queueMicrotask(() => {
        if (destroyed) return;
        dragging = false;
        if (preview !== null && latest !== null) latest = { ...latest, items: preview };
        if (latest !== null) render(latest.items, latest.today);
      });
    };

    /** What a drop of the bar `id` asks of its dates: the move in days, or the end that was put on a day. */
    const routeDates = (id: string, mode: string, original: Task): readonly GanttItem[] | null => {
      if (!edits || (mode !== "move" && mode !== "resize") || !g.isTaskExists(id)) return null;
      const { start_date: start, end_date: end } = g.getTask(id);
      if (!start || !end || !original.start_date || !original.end_date) return null;
      // The bar ends the day after its last day, at midnight.
      const first = dayOf(start);
      const last = addDays(dayOf(end), -1);
      const wasFirst = dayOf(original.start_date);
      const wasLast = addDays(dayOf(original.end_date), -1);
      let drag: DateDrag | null = null;
      if (mode === "move") {
        const days = daysBetween(wasFirst, first);
        if (days !== 0) drag = { mode: "move", days };
      } else if (first !== wasFirst) {
        drag = { mode: "resize", edge: "left", day: first };
      } else if (last !== wasLast) {
        drag = { mode: "resize", edge: "right", day: last };
      }
      return drag === null ? null : edits.dates(id, drag);
    };

    /** What a drop of the row `id` asks of the tree: the parent and the rows above it among its children. */
    const routeRow = (id: string, parent: string | number, index: number): readonly GanttItem[] | null => {
      if (!edits || !g.isTaskExists(id)) return null;
      const top = String(parent) === String(g.config.root_id);
      // The index counts the children of the new parent without the dragged row.
      const above = g
        .getChildren(parent)
        .map(String)
        .filter((child) => child !== id)
        .slice(0, index);
      return edits.move(id, { parent: top ? null : String(parent), above });
    };

    // A bar is dragged or resized, never its progress or a link, and only while an edit may start.
    on("onBeforeTaskDrag", (id: string, mode: string) =>
      editable && edits !== undefined && (mode === "move" || mode === "resize") && shown.has(String(id)) && edits.allowed(),
    );
    on("onTaskDragStart", () => {
      dragging = true;
    });
    // The drop is sent as a command; the library's own change of the dates is always vetoed.
    on("onBeforeTaskChanged", (id: string, mode: string, original: Task) => {
      finishDrag(routeDates(String(id), mode, original));
      return false;
    });
    // Rows move in marker mode, so nothing moves until the core has answered.
    on("onRowDragStart", () => {
      if (!editable || !edits?.allowed()) return false;
      dragging = true;
      return true;
    });
    on("onBeforeRowDragEnd", (id: string, parent: string | number, index: number) => {
      finishDrag(routeRow(String(id), parent, index));
      return false;
    });

    const rowElement = (id: string) =>
      root.querySelector<HTMLElement>(`${ROW}[data-task-id="${CSS.escape(id)}"]`);

    /** Gives the rows what makes them keyboard rows: a name, a level and a place in the tab order. */
    const markRows = () => {
      const rows = [...root.querySelectorAll<HTMLElement>(ROW)];
      if (stop === null || !rows.some((row) => row.dataset.taskId === stop)) {
        stop = rows[0]?.dataset.taskId ?? null;
      }
      for (const row of rows) {
        const id = row.dataset.taskId as string;
        if (!g.isTaskExists(id)) continue;
        const task = g.getTask(id) as TaskOf;
        row.tabIndex = id === stop ? 0 : -1;
        row.setAttribute("role", "row");
        row.setAttribute("aria-label", `${task.keel.key} ${task.keel.title}`);
        row.setAttribute("aria-level", String((task.$level ?? 0) + 1));
        row.setAttribute("aria-selected", String(selected === id));
        if (g.hasChild(id)) row.setAttribute("aria-expanded", String(!!task.$open));
        else row.removeAttribute("aria-expanded");
      }
      const grid = root.querySelector(".gantt_grid_data");
      grid?.setAttribute("role", "treegrid");
      grid?.setAttribute("aria-label", "Items");
      // The scrolling areas of the chart are not places to tab to: the rows are.
      for (const area of root.querySelectorAll<HTMLElement>(
        ".gantt_hor_scroll, .gantt_ver_scroll, .gantt_layout_cell, .gantt_layout_content, .gantt_grid_data, .gantt_data_area, .gantt_task, .gantt_task_bg",
      )) {
        if (!area.hasAttribute("tabindex")) area.tabIndex = -1;
      }
      markFocus();
    };

    /** Marks the bar of the row that has the keyboard focus, so that focus shows on the row and on its bar. */
    function markFocus() {
      const active = document.activeElement;
      const focused = active instanceof Element && root.contains(active) ? active.closest<HTMLElement>(ROW) : null;
      for (const bar of root.querySelectorAll<HTMLElement>(".gantt_task_line")) {
        bar.classList.toggle("keel-focus", focused !== null && bar.dataset.taskId === focused.dataset.taskId);
      }
    }
    on("onGanttRender", markRows);
    on("onDataRender", markRows);
    on("onGanttScroll", markRows);

    g.init(root);
    markRows();

    const onFocusIn = (event: FocusEvent) => {
      const row = event.target instanceof Element ? event.target.closest<HTMLElement>(ROW) : null;
      if (!row) return;
      stop = row.dataset.taskId ?? null;
      markRows();
    };
    const onFocusOut = (event: FocusEvent) => {
      const row = event.target;
      if (row instanceof HTMLElement && row.matches(ROW)) {
        for (const bar of root.querySelectorAll(".gantt_task_line.keel-focus")) bar.classList.remove("keel-focus");
        // The chart draws its rows again for its own reasons (the pane is resized, a refresh), and a
        // row that is taken out then takes the focus with it: give it to the row that replaces it.
        const id = row.dataset.taskId;
        queueMicrotask(() => {
          if (id === undefined || row.isConnected || destroyed) return;
          const active = document.activeElement;
          if (!active || active === document.body || !root.contains(active)) rowElement(id)?.focus({ preventScroll: true });
        });
      }
    };

    const onClick = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element) || target.closest(".gantt_tree_icon")) return;
      const hit = target.closest<HTMLElement>("[data-task-id]");
      const id = hit?.dataset.taskId;
      if (id && root.contains(hit) && g.isTaskExists(id)) options.onOpen(id);
    };

    /** Where a movement from `from` ends: the index among the rows that are shown, or `null`. */
    const destination = (command: GanttCommand, from: number): number | null => {
      const count = g.getVisibleTaskCount();
      if (count === 0) return null;
      if (command === "next-row") return Math.min(from + 1, count - 1);
      if (command === "previous-row") return Math.max(from - 1, 0);
      if (command === "first-row") return 0;
      if (command === "last-row") return count - 1;
      return null;
    };

    const reveal = (id: string) => {
      const top = g.getGlobalTaskIndex(id) * ROW_HEIGHT;
      const view = g.$grid_data.clientHeight;
      const { y } = g.getScrollState();
      if (top < y) g.scrollTo(null, top);
      else if (top + ROW_HEIGHT > y + view) g.scrollTo(null, top + ROW_HEIGHT - view);
    };

    const focusRow = (id: string): boolean => {
      if (!g.isTaskExists(id) || !g.isTaskVisible(id)) return false;
      reveal(id);
      const row = rowElement(id);
      if (!row) return false;
      row.focus({ preventScroll: true });
      return true;
    };

    const onKeyDown = (event: KeyboardEvent) => {
      const row = event.target instanceof Element ? event.target.closest<HTMLElement>(ROW) : null;
      if (!row || event.target !== row || event.defaultPrevented || event.isComposing) return;
      const command = COMMANDS.get(stepOf(event));
      if (!command) return;
      event.preventDefault();
      const id = row.dataset.taskId as string;
      if (DATE_KEYS.has(command)) {
        if (!event.repeat) edits?.key(command as DateKey, id);
        return;
      }
      if (command === "open") {
        if (!event.repeat) options.onOpen(id);
        return;
      }
      const to = destination(command, g.getGlobalTaskIndex(id));
      if (to === null) return;
      const target = g.getTaskByIndex(to);
      if (target && String(target.id) !== id) focusRow(String(target.id));
    };

    root.addEventListener("focusin", onFocusIn);
    root.addEventListener("focusout", onFocusOut);
    // In the capture phase: DHTMLX draws the row again when it selects it, which detaches the target.
    root.addEventListener("click", onClick, true);
    root.addEventListener("keydown", onKeyDown);
    cleanups.push(() => {
      root.removeEventListener("focusin", onFocusIn);
      root.removeEventListener("focusout", onFocusOut);
      root.removeEventListener("click", onClick, true);
      root.removeEventListener("keydown", onKeyDown);
    });

    const scrollToDate = (day: LocalDate) => {
      g.scrollTo(Math.max(0, g.posFromDate(dateOf(day)) - g.$task.clientWidth / 3), null);
    };

    /** Draws again with what changed in the configuration, keeping where the timeline is scrolled to. */
    const redraw = () => {
      const { x } = g.getScrollState();
      const left = rangeFrom === null ? null : g.dateFromPos(x);
      g.render();
      if (left !== null) g.scrollTo(g.posFromDate(left), null);
    };

    const applyItems = (items: readonly GanttItem[]) => {
      const wanted = new Set(items.map((item) => item.id));
      const gone: string[] = [];
      g.eachTask((task) => {
        if (!wanted.has(String(task.id))) gone.push(String(task.id));
      });
      for (const id of gone) {
        if (g.isTaskExists(id)) g.deleteTask(id);
        shown.delete(id);
      }
      const places = new Map<string, number>();
      for (const item of items) {
        const parent = item.parent ?? g.config.root_id;
        const index = places.get(String(parent)) ?? 0;
        places.set(String(parent), index + 1);
        const known = g.isTaskExists(item.id);
        if (!known) {
          g.addTask({ ...taskOf(item), open: true } as Task, parent, index);
        } else {
          const before = shown.get(item.id);
          if (!before || !sameItem(before, item)) {
            const task = g.getTask(item.id) as Task & Record<string, unknown>;
            Object.assign(task, taskOf(item));
            g.updateTask(item.id);
          }
          if (String(g.getParent(item.id)) !== String(parent) || g.getTaskIndex(item.id) !== index) {
            g.moveTask(item.id, index, parent);
          }
        }
        shown.set(item.id, item);
      }
    };

    /** Shows `items`: what changed in the rows and bars, the range of the timeline, the focus and the selection. */
    function render(items: readonly GanttItem[], today: LocalDate) {
      const focused = document.activeElement instanceof Element ? document.activeElement.closest<HTMLElement>(ROW) : null;
      const focusedId = focused && root.contains(focused) ? (focused.dataset.taskId ?? null) : null;
      ours = true;
      try {
        g.batchUpdate(() => applyItems(items));
      } finally {
        ours = false;
      }
      shown = new Map(items.map((item) => [item.id, item]));

      const extent = extentOf(items);
      const first = extent && extent.first < today ? extent.first : today;
      const last = extent && extent.last > today ? extent.last : today;
      const from = dateOf(first, -14);
      const to = dateOf(last, 30);
      const widened = rangeFrom === null || from < rangeFrom || rangeTo === null || to > rangeTo;
      if (widened) {
        rangeFrom = rangeFrom === null || from < rangeFrom ? from : rangeFrom;
        rangeTo = rangeTo === null || to > rangeTo ? to : rangeTo;
        g.config.start_date = rangeFrom;
        g.config.end_date = rangeTo;
        if (synced) redraw();
        else g.render();
      }
      if (!synced) {
        synced = true;
        const clamped = extent === null ? today : today < extent.first ? extent.first : today > extent.last ? extent.last : today;
        scrollToDate(clamped);
      }
      if (selected !== null && g.isTaskExists(selected) && g.getSelectedId() !== selected) g.selectTask(selected);
      markRows();
      if (focusedId !== null && document.activeElement !== rowElement(focusedId)) {
        const active = document.activeElement;
        if (!active || active === document.body || !root.contains(active)) rowElement(focusedId)?.focus({ preventScroll: true });
      }
    }

    return {
      instance: g,
      sync(items, today) {
        latest = { items, today };
        if (!dragging) render(items, today);
      },
      setScale(next) {
        if (next === scale) return;
        scale = next;
        applyScale(g, next);
        redraw();
      },
      scrollToToday(today) {
        scrollToDate(today);
      },
      select(id) {
        selected = id;
        if (id === null) {
          if (g.getSelectedId() !== null) g.unselectTask();
        } else if (g.isTaskExists(id) && g.getSelectedId() !== id) {
          g.selectTask(id);
        }
        markRows();
      },
      resize(paneWidth) {
        const next = columnSetOf(paneWidth);
        g.setSizes();
        if (next !== columnSet) {
          columnSet = next;
          g.config.columns = columnsFor(paneWidth);
          g.config.grid_width = gridWidthFor(paneWidth);
          // The layout made its grid cell at the width of the first drawing.
          (g.$ui.getView("grid") as unknown as { $config: { width: number } }).$config.width =
            g.config.grid_width;
          redraw();
        }
      },
      setEditable(next) {
        if (next === editable) return;
        editable = next;
        g.config.readonly = !next;
        redraw();
      },
      focusRow,
      destroy() {
        destroyed = true;
        for (const cleanup of cleanups) cleanup();
        g.destructor();
      },
    };
  } catch (error) {
    for (const cleanup of cleanups) cleanup();
    g.destructor();
    throw error;
  }
}

/** Which of the optional columns a pane has room for. */
function columnSetOf(paneWidth: number): string {
  return `${paneWidth >= KEY_COLUMN_MIN_PANE}/${paneWidth >= START_COLUMN_MIN_PANE}`;
}
