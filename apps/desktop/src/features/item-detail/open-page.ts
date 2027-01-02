// Going to the page of an item and leaving it: what the window's history holds then, and where the
// focus lands on the way back.
import type { AnyRouter, RouterHistory } from "@tanstack/react-router";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import { ask, workspaceSwitches } from "@/lib/core";

/** Whether the address is an item's page. */
export function isItemPage(pathname: string): boolean {
  return /^\/projects\/[^/]+\/items\/[^/]+\/?$/.test(pathname);
}

const overPage = (state: string) =>
  ["drawer", "sheet", "menu", "select", "popover", "combobox", "dialog", "alert-dialog", "command-dialog"]
    .map((popup) => `[data-slot=${popup}-popup]${state}`)
    .join(",");

/** A panel, dialog, menu or list over an item's page: one that is there, open, and on its way out. */
export const OVER_PAGE = overPage("");
export const OPEN_OVER_PAGE = overPage("[data-open]");
export const CLOSING_OVER_PAGE = overPage("[data-ending-style]");

/**
 * On the page's scrolling area while it has the focus only because nothing else had it: what the
 * focus belongs to, once it is drawn, takes it from there.
 */
export const KEPT_FOCUS = "data-kept-focus";

/**
 * Said on the document, before anything closes, when the page that is asked for is the one on show.
 * The page then takes the focus: neither it nor a panel over it gives it back to what had it.
 */
export const PAGE_ASKED_AGAIN = "keel:item-page-asked-again";

/** An address apart from the panel over it: the view it shows, and whether a panel is open. */
function viewOf(href: string): { view: string; panel: boolean } {
  const url = new URL(href, "http://keel.invalid");
  const panel = url.searchParams.has("item");
  url.searchParams.delete("item");
  url.searchParams.sort();
  return { view: `${url.pathname}?${url.searchParams}`, panel };
}

/** Whether a page is being opened. */
let opening = false;

/** What each entry of a history holds, by its place in it, as far as this run has seen. */
const histories = new WeakMap<RouterHistory, Map<number, { view: string; panel: boolean }>>();

/** Remembers the entries of `history` from now on; `openItemPage` reads them. */
export function trackHistory(history: RouterHistory): void {
  const entries = new Map<number, { view: string; panel: boolean }>();
  const record = () => entries.set(history.location.state.__TSR_index, viewOf(history.location.href));
  record();
  history.subscribe(record);
  histories.set(history, entries);
}

/** Goes `delta` entries through the history and resolves once it is there. */
function go(history: RouterHistory, delta: number): Promise<void> {
  return new Promise((resolve) => {
    const stop = history.subscribe(() => {
      stop();
      resolve();
    });
    history.go(delta);
  });
}

/**
 * Opens the page of an item, so that Back returns to the view with no panel over it. An open panel
 * is taken out of the history first: the history goes back to the view as it was before the panel
 * opened over it or, when that entry is not known, the current entry loses the panel. A call made
 * while another is under way does nothing: it would count the same entries again.
 */
export async function openItemPage(
  router: AnyRouter,
  target: { projectId: NodeId; itemId: NodeId },
): Promise<void> {
  if (opening) return;
  opening = true;
  try {
    await showItemPage(router, target);
  } finally {
    opening = false;
  }
}

async function showItemPage(
  router: AnyRouter,
  { projectId, itemId }: { projectId: NodeId; itemId: NodeId },
): Promise<void> {
  const { history } = router;
  if (history.location.pathname === `/projects/${projectId}/items/${itemId}`) {
    document.dispatchEvent(new Event(PAGE_ASKED_AGAIN));
  }
  const here = viewOf(history.location.href);
  if (here.panel) {
    const entries = histories.get(history);
    const at = history.location.state.__TSR_index;
    let index = at - 1;
    for (let entry = entries?.get(index); entry?.panel && entry.view === here.view; entry = entries?.get(index)) {
      index -= 1;
    }
    if (entries?.get(index)?.view === here.view) {
      await go(history, index - at);
    } else {
      await router.navigate({
        to: ".",
        search: (previous: Record<string, unknown>) => ({ ...previous, item: undefined }),
        replace: true,
      });
      // The browser's history writes a replacement late, and a push at once would take its place.
      history.flush();
    }
  }
  await router.navigate({
    to: "/projects/$projectId/items/$itemId",
    params: { projectId, itemId },
    search: {},
  });
}

/**
 * Opens the page of an item of which only the ID is at hand: the core says which project it is in.
 * An item the core does not give (it is gone, or the read failed) is opened in the panel, which
 * says which of the two it is and offers the retry. Nothing happens once the person has gone
 * elsewhere in the meantime.
 */
export async function openItemPageById(router: AnyRouter, itemId: NodeId): Promise<void> {
  const from = router.history.location.href;
  const switches = workspaceSwitches();
  let detail: ItemDetail_Serialize | null = null;
  try {
    detail = await ask({ type: "get_item", id: itemId, include_deleted: false }, "item");
  } catch {
    // The panel reads the item again and shows the failure.
  }
  if (switches !== workspaceSwitches() || router.history.location.href !== from) return;
  if (detail) {
    await openItemPage(router, { projectId: detail.project, itemId });
    return;
  }
  await router.navigate({
    to: ".",
    search: (previous: Record<string, unknown>) => ({ ...previous, item: itemId }),
  });
}

/** How long a view that is coming back is given to draw the item that gets the focus. */
const RETURN_FRAMES = 60;

/** The element of an item in the view on screen that the view's keys start from. */
function elementOf({ id, key }: { id: NodeId; key: string | undefined }): HTMLElement | null {
  const escaped = CSS.escape(id);
  const marked = document.querySelector<HTMLElement>(
    [
      `[data-item-id="${escaped}"] [data-row-focus]`,
      `[data-slot=board-card][data-item-id="${escaped}"] [data-slot=item-card] > button`,
      `[data-slot=calendar-chip][data-item-id="${escaped}"]`,
      `.gantt_grid_data .gantt_row[data-task-id="${escaped}"]`,
    ].join(","),
  );
  if (marked || key === undefined) return marked;
  // A search result names its item by the key in its cells.
  const row = [...document.querySelectorAll("[data-slot=item-row]")].find((candidate) =>
    [...candidate.querySelectorAll("[role=cell]")].some((cell) => cell.textContent === key),
  );
  return row?.querySelector<HTMLElement>("[data-row-focus]") ?? null;
}

/**
 * Puts the focus on the item whose page was left, once the view it returns to has drawn it. Focus
 * that is somewhere (on a link that was followed, say) is left there; the search field that the
 * search page focuses by itself does not count, as long as nothing is typed into it and the person
 * has not pressed the pointer.
 */
export function focusItemInView(item: { id: NodeId; key: string | undefined }): void {
  let frames = 0;
  let typed: string | undefined;
  let pressed = false;
  window.addEventListener("pointerdown", () => (pressed = true), { capture: true, once: true });
  const attempt = () => {
    if (pressed) return;
    const active = document.activeElement;
    if (active instanceof HTMLInputElement && active.type === "search") {
      typed ??= active.value;
      if (active.value !== typed) return;
    } else if (active && active !== document.body) return;
    const element = elementOf(item);
    if (element) element.focus();
    else if ((frames += 1) < RETURN_FRAMES) requestAnimationFrame(attempt);
  };
  requestAnimationFrame(attempt);
}
