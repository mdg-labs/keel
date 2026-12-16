import {
  type KeyboardEvent as ReactKeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
} from "react";
import { KEYMAP } from "@/features/commands/keymap";
import { stepOf } from "@/features/commands/shortcuts";
import type { EditableField } from "./columns";

/** What a key of the keymap's `list` scope asks of the row that has the focus. */
export type ListCommand =
  | "next"
  | "previous"
  | "first"
  | "last"
  | "page-up"
  | "page-down"
  | "open"
  | "status"
  | "priority"
  | "assignees"
  | "due"
  | "delete";

const PREFIX = "list:";

/** How many frames the focus is waited for after a panel has closed: a second or so. */
const RESTORE_FRAMES = 60;

const COMMANDS: ReadonlyMap<string, ListCommand> = new Map(
  KEYMAP.filter((binding) => binding.scope === "list").flatMap((binding) =>
    binding.keys.map((keys): [string, ListCommand] => [
      keys,
      binding.id.slice(PREFIX.length) as ListCommand,
    ]),
  ),
);

/** The cells whose editor a key opens on the row. */
const EDITS: Partial<Record<ListCommand, EditableField>> = {
  status: "status",
  priority: "priority",
  assignees: "assignees",
  due: "due",
};

/** A row of the list: the item it shows is on it (`ListRow`). */
const ROW = "[data-item-id]";
/** The element of a row that takes the keyboard focus for the row: its title (`data-row-focus`). */
const ROW_FOCUS = "[data-row-focus]";

/**
 * The title button of the row that a key press is for, or `null` when the press is not for a row:
 * it must come from the title button itself, inside the element the handler is on (a press in a
 * popup or a dialog that React lifts through its portal is not), and nothing may have handled it.
 * Everywhere else in a row a key belongs to the control that has the focus.
 */
function titleOf(event: ReactKeyboardEvent<HTMLElement>): HTMLElement | null {
  const target = event.target;
  if (!(target instanceof HTMLElement) || !event.currentTarget.contains(target)) return null;
  if (event.defaultPrevented || event.nativeEvent.isComposing) return null;
  return target.matches(ROW_FOCUS) && target.closest(ROW) ? target : null;
}

/** How many rows a page up or down moves: the rows that fit in the pane, less the one kept in view. */
function pageOf(row: Element, scroller: HTMLElement | null): number {
  const height = row.getBoundingClientRect().height;
  if (!scroller || height === 0) return 10;
  return Math.max(1, Math.floor(scroller.clientHeight / height) - 1);
}

/** The index of the row a movement ends on, kept inside the rows; `null` for a command that is not a movement. */
function destination(command: ListCommand, from: number, page: number, count: number): number | null {
  let to: number;
  if (command === "next") to = from + 1;
  else if (command === "previous") to = from - 1;
  else if (command === "first") to = 0;
  else if (command === "last") to = count - 1;
  else if (command === "page-down") to = from + page;
  else if (command === "page-up") to = from - page;
  else return null;
  return Math.min(Math.max(to, 0), count - 1);
}

/**
 * The keys of a row that change something: `s`, `p`, `a` and `d` open the editor of the cell,
 * Delete asks to delete the item. Called by the row that holds the focus's title; `readOnly` leaves
 * all of them without effect, as the controls they open are.
 */
export function onRowKeyDown(
  event: ReactKeyboardEvent<HTMLElement>,
  actions: { edit: (field: EditableField) => void; remove: () => void; readOnly: boolean },
) {
  if (!titleOf(event) || event.repeat) return;
  const command = COMMANDS.get(stepOf(event.nativeEvent));
  if (!command) return;
  const field = EDITS[command];
  if (!field && command !== "delete") return;
  // The key is taken even where it does nothing, or the letter would reach the editor it opens.
  event.preventDefault();
  if (actions.readOnly) return;
  if (field) actions.edit(field);
  else actions.remove();
}

/**
 * The keyboard of the list's rows. The title of every row is its focus target, and one of them
 * at a time is a tab stop (the one that last had the focus, the first row until one has), and the
 * arrows, `j`, `k`, Home, End, PageUp and PageDown move between the rows. The cell controls and
 * the drag handle of every row stay tab stops of their own. `tableRef` goes on the element that holds the rows and `onKeyDown` on the
 * same element; `scroller` is the pane that scrolls them. When the panel of `openItem` closes and
 * the focus has nowhere to go, it is put on that item's row.
 */
export function useRowKeyboard(scroller: RefObject<HTMLElement | null>, openItem?: string) {
  const table = useRef<HTMLElement | null>(null);
  const tableRef = useCallback((element: HTMLElement | null) => {
    table.current = element;
    if (!element) return;
    let stop: HTMLElement | null = null;
    const titles = () => [...element.querySelectorAll<HTMLElement>(`${ROW} ${ROW_FOCUS}`)];
    const sync = () => {
      const all = titles();
      if (!stop || !all.includes(stop)) stop = all[0] ?? null;
      for (const title of all) title.tabIndex = title === stop ? 0 : -1;
    };
    const onFocusIn = (event: FocusEvent) => {
      const row = event.target instanceof Element ? event.target.closest(ROW) : null;
      const title = row?.querySelector<HTMLElement>(ROW_FOCUS);
      if (!title || !element.contains(title)) return;
      stop = title;
      sync();
    };
    sync();
    // Rows come and go as pages load, groups open and rows move; each has to be given its stop.
    const observer = new MutationObserver(sync);
    observer.observe(element, { childList: true, subtree: true });
    element.addEventListener("focusin", onFocusIn);
    return () => {
      observer.disconnect();
      element.removeEventListener("focusin", onFocusIn);
      table.current = null;
    };
  }, []);

  // The panel gives the focus back to what had it before it opened, which is nothing when a click
  // on the row opened it, and the focus is then lost with the panel.
  const opened = useRef(openItem);
  useEffect(() => {
    const closed = opened.current;
    opened.current = openItem;
    if (closed === undefined || openItem !== undefined) return;
    let frame = 0;
    let frames = 0;
    const restore = () => {
      const active = document.activeElement;
      const lost = !active || active === document.body;
      if (!lost && !active.closest("[role=dialog]")) return;
      const title = table.current?.querySelector<HTMLElement>(
        `${ROW}[data-item-id="${CSS.escape(closed)}"] ${ROW_FOCUS}`,
      );
      if (!title) return;
      if (lost) title.focus();
      else if ((frames += 1) < RESTORE_FRAMES) frame = requestAnimationFrame(restore);
    };
    frame = requestAnimationFrame(restore);
    return () => cancelAnimationFrame(frame);
  }, [openItem]);

  const onKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLElement>) => {
      const current = titleOf(event);
      if (!current) return;
      const command = COMMANDS.get(stepOf(event.nativeEvent));
      if (!command) return;
      const titles = [
        ...event.currentTarget.querySelectorAll<HTMLElement>(`${ROW} ${ROW_FOCUS}`),
      ];
      const index = titles.indexOf(current);
      const page = pageOf(current.closest(ROW) as Element, scroller.current);
      const target = destination(command, index, page, titles.length);
      if (target === null || index < 0) return;
      event.preventDefault();
      const to = titles[target];
      if (!to || to === current) return;
      // The browser's own scroll for the focus would put the title, not the row, at the edge and
      // ignore the row's scroll margin, which keeps it clear of the sticky lines above.
      to.focus({ preventScroll: true });
      to.closest(ROW)?.scrollIntoView({ block: "nearest" });
    },
    [scroller],
  );

  return { tableRef, onKeyDown };
}
