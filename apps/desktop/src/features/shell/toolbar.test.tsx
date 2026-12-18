// The bars are sized by the stylesheet, and the sidebar is hidden below the `md` breakpoint.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { LAST_OPEN_KEY } from "@/features/shell/device-state";
import { installMatchMedia } from "@/test/match-media";
import { answersDrawn } from "@/test/answers-drawn";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { renderApp } from "./render-app";
import { Toolbar } from "./toolbar";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";

function seed(count = 2): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  for (let index = 1; index <= count; index += 1) {
    const item = node(`i${index}`, "task", `KEEL-${index}`, `Task ${index}`);
    item.status = TODO;
    shell.state.items.push(item);
  }
  return shell;
}

beforeEach(async () => {
  await page.viewport(1024, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const toolbar = () => document.querySelector<HTMLElement>("[data-slot=toolbar]");
const height = (element: Element | null) => (element as HTMLElement).getBoundingClientRect().height;

describe("the toolbar", () => {
  it("is 40 px high with a hairline below, with the start on the left and the controls then the end on the right", async () => {
    await renderWithCore(
      <Toolbar
        controls={<button type="button">Filter</button>}
        end={<button type="button">Create</button>}
        start={<span>Start</span>}
      />,
    );
    const element = toolbar();
    expect(element).not.toBeNull();
    expect(height(element)).toBe(40);
    expect(getComputedStyle(element as HTMLElement).borderBottomWidth).toBe("1px");
    const start = (element as HTMLElement).querySelector("[data-slot=toolbar-start]") as HTMLElement;
    const end = (element as HTMLElement).querySelector("[data-slot=toolbar-end]") as HTMLElement;
    expect(start.textContent).toBe("Start");
    expect(end.textContent).toBe("FilterCreate");
    expect(start.getBoundingClientRect().right).toBeLessThanOrEqual(end.getBoundingClientRect().left);
  });
});

describe("the toolbar of a project", () => {
  it("holds the view switch and the count on the left, the settings and New item on the right", async () => {
    seed(2);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("2 items", { exact: true })).toBeInTheDocument();
    const element = toolbar() as HTMLElement;
    expect(height(element)).toBe(40);
    expect(getComputedStyle(element).borderBottomWidth).toBe("1px");
    // It does not wrap or clip at 1024 px.
    expect(element.scrollWidth).toBeLessThanOrEqual(element.clientWidth);

    const start = element.querySelector("[data-slot=toolbar-start]") as HTMLElement;
    const end = element.querySelector("[data-slot=toolbar-end]") as HTMLElement;
    const group = start.querySelector("[data-slot=segmented-control]") as HTMLElement;
    expect(height(group)).toBe(28);
    expect(group.textContent).toBe("ListBoardCalendarGantt");
    expect(start.querySelector("[data-slot=count]")?.textContent).toBe("2 items");
    const count = getComputedStyle(start.querySelector("[data-slot=count]") as HTMLElement);
    expect(count.fontSize).toBe("12px");
    expect(count.fontVariantNumeric).toContain("tabular-nums");
    expect(end.querySelector("a[aria-label='Project settings']")).not.toBeNull();
    expect(Array.from(end.querySelectorAll("button")).at(-1)?.textContent).toBe("New item");
    // The one primary button of the view.
    expect(document.querySelectorAll("main button[class*='bg-primary']")).toHaveLength(1);
  });

  it("names the settings link with a tooltip", async () => {
    seed();
    await renderApp("/projects/p1/list");
    const settings = page.getByRole("link", { name: "Project settings", exact: true });
    await expect.element(settings).toBeInTheDocument();
    await settings.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("Project settings");
  });

  it("counts the items the filter leaves, and none while it loads or when it failed", async () => {
    const shell = seed(3);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("status", { name: "Loading items" })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=count]")).toBeNull();
    release();
    await expect.element(page.getByText("3 items", { exact: true })).toBeInTheDocument();
  });

  it("shows no count when the items could not be loaded", async () => {
    const shell = seed(1);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("The items could not be loaded", { exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=count]")).toBeNull();
  });

  it("says 1 item for one", async () => {
    seed(1);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("1 item", { exact: true })).toBeInTheDocument();
  });

  it("shows no count on the board", async () => {
    seed(2);
    const { client } = await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("region", { name: "To do", exact: true })).toBeInTheDocument();
    // The count of a list comes with the items; the board shows its items too, so none is shown
    // once they are drawn.
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    await answersDrawn(client);
    expect(document.querySelector("[data-slot=toolbar] [data-slot=count]")).toBeNull();
  });

  it("switches the view with the filter, the sort and the grouping kept, and remembers the view", async () => {
    seed();
    const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));
    const { router } = await renderApp(
      `/projects/p1/list?filter=${filter}&sort=title&dir=descending&group=status`,
    );
    const list = page.getByRole("link", { name: "List", exact: true });
    const board = page.getByRole("link", { name: "Board", exact: true });
    await expect.element(list).toHaveAttribute("aria-current", "page");
    await expect.element(board).not.toHaveAttribute("aria-current");

    await board.click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(router.state.location.search).toMatchObject({
      sort: "title",
      dir: "descending",
      group: "status",
      filter: { v: 1, all: [{ field: "status", is: [DOING] }] },
    });
    await expect.element(board).toHaveAttribute("aria-current", "page");
    await expect
      .poll(() => window.localStorage.getItem(LAST_OPEN_KEY))
      .toBe(JSON.stringify({ projectId: "p1", view: "board" }));

    await list.click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toMatchObject({ sort: "title", group: "status" });
    await expect
      .poll(() => window.localStorage.getItem(LAST_OPEN_KEY))
      .toBe(JSON.stringify({ projectId: "p1", view: "list" }));
  });

  it("can be driven from the keyboard, with a visible focus", async () => {
    seed();
    await renderApp("/projects/p1/list");
    const board = page.getByRole("link", { name: "Board", exact: true });
    await expect.element(board).toBeInTheDocument();
    (board.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(board).toHaveAttribute("aria-current", "page");
    (board.element() as HTMLElement).focus();
    const outline = getComputedStyle(board.element());
    expect(outline.outlineWidth).toBe("2px");
    expect(outline.outlineColor).not.toBe("rgba(0, 0, 0, 0)");
  });

  it.each([
    ["list", "/projects/p1/list"],
    ["board", "/projects/p1/board"],
  ])("opens the New item dialog of the project from the %s", async (_view, path) => {
    const shell = seed();
    await renderApp(path);
    await page.getByRole("button", { name: "New item", exact: true }).click();
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
    // Nothing is created before the form is submitted.
    expect(shell.callsOf("core_execute:create_item")).toEqual([]);
  });

  it("creates an item from the dialog the toolbar opens, and the item appears in the list", async () => {
    const shell = seed(1);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "New item", exact: true }).click();
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
    await page.getByRole("dialog").getByRole("textbox").first().fill("From the dialog");
    await userEvent.keyboard("{Enter}");
    await expect
      .poll(() =>
        shell
          .callsOf("core_execute:create_item")
          .map((call) => (call.payload as { command: Record<string, unknown> }).command),
      )
      .toMatchObject([{ type: "create_item", kind: "task", parent: "p1", title: "From the dialog" }]);
    await expect
      .element(page.getByRole("button", { name: "From the dialog", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("dialog", { name: "New item" })).not.toBeInTheDocument();
  });

  it("is not on the list's own, and the list fills the pane edge to edge below the toolbar", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("2 items", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("button", { name: "New item", exact: true }).elements()).toHaveLength(1);
    const pane = document.querySelector("main") as HTMLElement;
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    expect(scroller.getBoundingClientRect().left).toBe(pane.getBoundingClientRect().left);
    expect(scroller.getBoundingClientRect().width).toBe(pane.getBoundingClientRect().width);
    expect(scroller.getBoundingClientRect().top).toBeGreaterThanOrEqual(
      (toolbar() as HTMLElement).getBoundingClientRect().bottom,
    );
  });

  it.each([800, 600])(
    "keeps a list long enough to scroll inside the window at 1024 x %i",
    async (windowHeight) => {
      seed(60);
      await page.viewport(1024, windowHeight);
      await renderApp("/projects/p1/list");
      await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
      const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
      expect(scroller.scrollHeight).toBeGreaterThan(scroller.clientHeight);
      expect(document.documentElement.scrollHeight).toBeLessThanOrEqual(window.innerHeight);
    },
  );

  it("lets the board run edge to edge below the toolbar", async () => {
    seed();
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("region", { name: "To do", exact: true })).toBeInTheDocument();
    const pane = document.querySelector("main") as HTMLElement;
    const board = document.querySelector("[data-testid=board]") as HTMLElement;
    expect(board.getBoundingClientRect().left).toBe(pane.getBoundingClientRect().left);
    expect(board.getBoundingClientRect().width).toBe(pane.getBoundingClientRect().width);
  });

  it("keeps the duplicate-prefix alert under the header bar, above the toolbar", async () => {
    const shell = seed();
    shell.state.projects.push(node("p3", "project", "KEEL", "Keel again"));
    await renderApp("/projects/p3/list");
    const alert = page.getByText("Duplicate key prefix", { exact: true });
    await expect.element(alert).toBeInTheDocument();
    expect(alert.element().getBoundingClientRect().bottom).toBeLessThanOrEqual(
      (toolbar() as HTMLElement).getBoundingClientRect().top,
    );
  });
});

describe("the project route's own states", () => {
  it("shows the loading state while the projects load", async () => {
    const shell = seed();
    shell.state.gates.set("core_query:list_projects", new Promise<void>(() => {}));
    await renderApp("/projects/p1/list");
    expect(page.getByRole("status", { name: "Loading project", exact: true }).elements()).toHaveLength(0);
    await expect.element(page.getByRole("status", { name: "Loading project", exact: true })).toBeInTheDocument();
    const loading = page.getByRole("status", { name: "Loading project", exact: true }).element();
    expect(loading.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(loading.querySelectorAll(".animate-spin")).toHaveLength(0);
    expect(loading.querySelector("[data-testid=board-skeleton]")).toBeNull();
    expect(toolbar()).toBeNull();
  });

  it("shows the lanes of a board while the projects load on the board", async () => {
    const shell = seed();
    shell.state.gates.set("core_query:list_projects", new Promise<void>(() => {}));
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("status", { name: "Loading project", exact: true })).toBeInTheDocument();
    const loading = page.getByRole("status", { name: "Loading project", exact: true }).element();
    expect(loading.querySelectorAll("[data-testid=board-skeleton] > div")).toHaveLength(3);
    expect(loading.querySelectorAll(".animate-spin")).toHaveLength(0);
  });

  it("shows the error with a retry when the projects cannot be read", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByText("The project could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await page.getByRole("main").getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("heading", { level: 1, name: "Keel" })).toBeInTheDocument();
  });

  it("says when the project does not exist, without a toolbar", async () => {
    seed();
    await renderApp("/projects/nope/board");
    await expect.element(page.getByText("Project not found", { exact: true })).toBeInTheDocument();
    expect(toolbar()).toBeNull();
  });
});
