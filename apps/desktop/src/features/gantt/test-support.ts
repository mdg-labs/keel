// Support for the Gantt chart's tests: a mock shell with one project, its workflow and a way to add
// items with dates and a parent, and what the tests look at in the chart's DOM.
import { vi } from "vitest";
import { emulateDatePredicates } from "@/features/calendar/test-core";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { installMockCore, node, person, workflow } from "@/test/mock-core";

export type Shell = ReturnType<typeof installMockCore>;

export const TODO = "s-todo";
export const DOING = "s-doing";
export const DONE = "s-done";

/** Wednesday 16 December 2026, the day the clock stands on. */
export const NOW = new Date(2026, 11, 16, 12, 0, 0);

/** A shell with the projects `p1` and `p2`, a workflow of three statuses and no items. */
export function seed(options: { readOnly?: boolean } = {}): Shell & {
  asked: { limit?: number; offset?: number }[];
} {
  const shell = installMockCore(options);
  const { pages: asked } = emulateDatePredicates();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  return Object.assign(shell, { asked });
}

export type ItemSpec = {
  id: string;
  kind?: "epic" | "task" | "subtask";
  title: string;
  start?: string;
  due?: string;
  parent?: string;
  status?: string;
  rank?: string;
};

let numbered = 0;

/** Restarts the numbers of the keys, so that every test names its items the same. */
export function resetKeys(): void {
  numbered = 0;
}

/** Adds an item to the project `p1`; its key is the next number, its rank that number unless given. */
export function addItem(shell: Shell, spec: ItemSpec) {
  numbered += 1;
  const item = node(spec.id, spec.kind ?? "task", `KEEL-${numbered}`, spec.title);
  item.status = spec.status ?? TODO;
  item.start_date = spec.start ?? null;
  item.due_date = spec.due ?? null;
  item.rank = spec.rank ?? String(numbered).padStart(3, "0");
  shell.state.items.push(item);
  // An item at the top is under the project, which `list_children` of the mock reads from here.
  shell.state.parents.set(spec.id, spec.parent ?? "p1");
  return item;
}

/**
 * The items of most tests, in the order the outline shows them: a later epic whose rank puts it
 * first, an epic with two tasks and a subtask, an undated task and an item with one date.
 */
export function seedOutline(shell: Shell) {
  addItem(shell, { id: "e2", kind: "epic", title: "Later", start: "2026-12-28", rank: "000" });
  addItem(shell, { id: "e1", kind: "epic", title: "Launch", start: "2026-12-01", due: "2026-12-20" });
  addItem(shell, { id: "t1", title: "Design", start: "2026-12-03", due: "2026-12-10", parent: "e1", status: DOING });
  addItem(shell, { id: "s1", kind: "subtask", title: "Sketch", start: "2026-12-04", due: "2026-12-06", parent: "t1", status: DONE });
  addItem(shell, { id: "t2", title: "Review <b>docs</b>", due: "2026-12-12", parent: "e1" });
  addItem(shell, { id: "t3", title: "Undated" });
}

/**
 * Items for the tests of the links: `a` (KEEL-1, 1 to 5 December), `b` (KEEL-2, 8 to 12 December),
 * `c` (KEEL-3, 4 to 9 December), `d` (KEEL-4, 14 to 18 December) and `u` (KEEL-5, no dates), and
 * two dependencies: `a` before `b` (kept: `b` starts after `a` is due) and `a` before `c`
 * (violated: `c` starts before `a` is due).
 */
export function seedLinks(shell: Shell) {
  addItem(shell, { id: "a", title: "Design", start: "2026-12-01", due: "2026-12-05" });
  addItem(shell, { id: "b", title: "Build", start: "2026-12-08", due: "2026-12-12" });
  addItem(shell, { id: "c", title: "Review", start: "2026-12-04", due: "2026-12-09" });
  addItem(shell, { id: "d", title: "Docs", start: "2026-12-14", due: "2026-12-18" });
  addItem(shell, { id: "u", title: "Undated" });
  shell.state.dependencies.push(dependency("dep1", "a", "b"), dependency("dep2", "a", "c"));
}

/** Makes every read of the items, or of what `type` names, fail, as the core's own answer, while it is on. */
export function failReads(type = "items") {
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
    }
  ).__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  let failing = false;
  internals.invoke = async (command, args, options) => {
    const query = command === "core_query" ? (args as { query: { type: string } }).query : null;
    if (failing && query?.type === type) throw { kind: "storage", message: "storage: the index is busy" };
    return invoke(command, args, options);
  };
  return {
    on: () => {
      failing = true;
    },
    off: () => {
      failing = false;
    },
  };
}

/** The drawing of the link of the dependency `id` (the element that holds its lines), if it is drawn. */
export const linkOf = (id: string) => document.querySelector<HTMLElement>(`.gantt_task_link[data-link-id="${id}"]`);

/** The IDs of the links that are drawn, in the order of their dependencies. */
export const linkIds = () =>
  [...document.querySelectorAll<HTMLElement>(".gantt_task_link")].map((link) => link.dataset.linkId).sort();

/** The IDs of the rows the grid draws, top to bottom. */
export const rowIds = () =>
  [...document.querySelectorAll<HTMLElement>(".gantt_grid_data .gantt_row")]
    .sort((a, b) => a.offsetTop - b.offsetTop)
    .map((row) => row.dataset.taskId);

export const rowOf = (id: string) =>
  document.querySelector<HTMLElement>(`.gantt_grid_data .gantt_row[data-task-id="${id}"]`);

export const barOf = (id: string) =>
  document.querySelector<HTMLElement>(`.gantt_task_line[data-task-id="${id}"]`);

/** The IDs of the items that have a bar. */
export const barIds = () =>
  [...document.querySelectorAll<HTMLElement>(".gantt_task_line")].map((bar) => bar.dataset.taskId);

/** What a dialog, a message or a form of DHTMLX looks like in the document. */
export const DHTMLX_DIALOGS =
  ".gantt_modal_box, .gantt_popup_button, .gantt-info, .gantt_cal_light, .gantt_cal_cover, .gantt_cal_quick_info, .gantt_window_modal";

/** What of the chart can be seen and changed, as text: the rows, the bars and where they are. */
export function chartState(): string {
  const rows = [...document.querySelectorAll<HTMLElement>(".gantt_grid_data .gantt_row")]
    .sort((a, b) => a.offsetTop - b.offsetTop)
    .map((row) => `${row.dataset.taskId}|${row.textContent}`);
  const bars = [...document.querySelectorAll<HTMLElement>(".gantt_task_line")].map(
    (bar) => `${bar.dataset.taskId}|${bar.style.left}|${bar.style.width}|${bar.getAttribute("aria-label")}`,
  );
  return [...rows, ...bars].join("\n");
}

/**
 * How long a chart may take to be drawn. The first chart of a test file loads its chunk, and the
 * library with it, while the test waits, and a busy machine draws any chart late and takes a hover
 * over it late: each takes longer than the second that `vi.waitFor` gives by itself.
 */
export const DRAWN_WITHIN = 10_000;

const frame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
const task = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/**
 * Returns once nothing is left to draw the chart again. The chart makes new rows and bars when its
 * pane changes size, which a ResizeObserver tells it with the next frame, and a busy machine delays
 * that frame: an element looked up before it is gone after it, so a drag does not find it, and a
 * tooltip that was still to show never does. The chart is settled when two frames in a row have
 * passed in which no node of the document came or went. A test calls this before it looks up what
 * the pointer is to act on.
 */
export async function chartSettled(): Promise<void> {
  let changed: boolean;
  const observer = new MutationObserver(() => {
    changed = true;
  });
  observer.observe(document.body, { childList: true, subtree: true });
  const until = performance.now() + DRAWN_WITHIN;
  try {
    for (let still = 0; still < 2; still = changed ? 0 : still + 1) {
      if (performance.now() > until) throw new Error("the chart is still being drawn again");
      changed = false;
      await frame();
      await task();
    }
  } finally {
    observer.disconnect();
  }
}

/** Waits until `check` holds of a chart that is being drawn for the first time, and until the chart is settled. */
export async function untilDrawn(check: () => void): Promise<void> {
  await vi.waitFor(check, { timeout: DRAWN_WITHIN });
  await chartSettled();
}
