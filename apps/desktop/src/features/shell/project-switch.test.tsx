// The bars are sized by the stylesheet, and the sidebar is hidden below the `md` breakpoint.
import { clearMocks } from "@tauri-apps/api/mocks";
import {
  createMemoryHistory,
  createRoute,
  createRootRoute,
  createRouter,
} from "@tanstack/react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import App from "@/App";
import { coreQueryKey } from "@/lib/query-client";
import { rootRouteOptions } from "@/routes/root";
import { routerOptions } from "@/routes/router";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ProjectSwitch } from "./project-switch";
import { renderApp } from "./render-app";

type Shell = ReturnType<typeof installMockCore>;

function seed(titleOfFirst = "Keel"): Shell {
  const shell = installMockCore();
  shell.state.projects.push(
    node("p1", "project", "KEEL", titleOfFirst),
    node("p2", "project", "WEB", "Website"),
    node("p3", "project", "OPS", "Operations"),
  );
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

/** Renders the switch of the project p1 on a route tree of one test page, `/probe`. */
async function renderProbe() {
  const root = createRootRoute(rootRouteOptions);
  const probe = createRoute({
    getParentRoute: () => root,
    path: "/probe",
    component: () => <ProjectSwitch project={node("p1", "project", "KEEL", "Keel")} view="list" />,
  });
  const router = createRouter({
    ...routerOptions,
    routeTree: root.addChildren([probe]),
    history: createMemoryHistory({ initialEntries: ["/probe"] }),
  });
  return renderWithCore(<App router={router} />);
}

const heading = () => page.getByRole("heading", { level: 1 });
const switcher = (name = "Keel") => page.getByRole("button", { name, exact: true });
const bar = () => document.querySelector<HTMLElement>("[data-slot=header-bar]");

describe("the project switch in the header bar", () => {
  it("is the project's name as the page heading and a button, after the workspace", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(heading()).toHaveTextContent("Keel");
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    await expect.element(switcher()).toBeInTheDocument();
    expect(switcher().element().closest("h1")).toBe(heading().element());
    expect(heading().element().closest("[data-slot=header-bar]")).not.toBeNull();
    const crumbs = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])].map(
      (item) => item.textContent,
    );
    expect(crumbs).toEqual(["My workspace", "Keel"]);
  });

  it("offers the other live projects, not the open one, and opens the chosen one in the same view", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board");
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: /Website/ })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: /Operations/ })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: /Keel/ }).elements()).toHaveLength(0);

    await page.getByRole("menuitem", { name: /Website/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/board");
    await expect.element(heading()).toHaveTextContent("Website");
    await expect
      .poll(() => window.localStorage.getItem("keel.last-open"))
      .toBe(JSON.stringify({ projectId: "p2", view: "board" }));
  });

  it("opens the calendar of the chosen project when the calendar is open", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/calendar");
    await switcher().click();
    await page.getByRole("menuitem", { name: /Website/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/calendar");
    await expect
      .poll(() => window.localStorage.getItem("keel.last-open"))
      .toBe(JSON.stringify({ projectId: "p2", view: "calendar" }));
  });

  it("opens the Gantt chart of the chosen project when the Gantt chart is open", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/gantt");
    await switcher().click();
    await page.getByRole("menuitem", { name: /Website/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/gantt");
    await expect
      .poll(() => window.localStorage.getItem("keel.last-open"))
      .toBe(JSON.stringify({ projectId: "p2", view: "gantt" }));
  });

  it("opens the list of the chosen project when the list is open, without the filter of this one", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?sort=title&dir=descending&group=status");
    await switcher().click();
    await page.getByRole("menuitem", { name: /Operations/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p3/list");
    expect(router.state.location.search).toEqual({});
  });

  it("says so when there is no other project", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await renderApp("/projects/p1/list");
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: "No other projects" })).toBeInTheDocument();
  });

  it("says the projects are loading, not that there are none, while the list has not answered", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_projects",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderProbe();
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: "Loading projects" })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: "No other projects" }).elements()).toHaveLength(0);
    release();
    await expect.element(page.getByRole("menuitem", { name: /Website/ })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: "Loading projects" }).elements()).toHaveLength(0);
  });

  it("says the list failed to load and asks again from the menu, which stays open", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is gone" }),
    );
    await renderProbe();
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: "Could not load projects" })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: "No other projects" }).elements()).toHaveLength(0);

    await page.getByRole("menuitem", { name: "Try again" }).click();
    await expect.element(page.getByRole("menuitem", { name: /Website/ })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: /Operations/ })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: "Could not load projects" }).elements()).toHaveLength(0);
    expect(
      shell.calls.filter((call) => call.command === "core_query" && JSON.stringify(call.payload).includes("list_projects")),
    ).toHaveLength(2);
  });

  it("keeps the projects that loaded when a later refresh fails", async () => {
    const shell = seed();
    const { client } = await renderProbe();
    const key = coreQueryKey({ type: "list_projects" });
    await expect.poll(() => client.getQueryState(key)?.status).toBe("success");
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is gone" }),
    );
    await client.refetchQueries({ queryKey: key, exact: true });
    expect(client.getQueryState(key)?.status).toBe("error");

    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: /Website/ })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: "Could not load projects" }).elements()).toHaveLength(0);
  });

  it.each([
    ["the list", "/projects/p1/list"],
    ["the board", "/projects/p1/board"],
  ])("shows the name in full on %s when there is room", async (_view, path) => {
    seed();
    await page.viewport(1280, 800);
    await renderApp(path);
    await expect.element(switcher()).toBeInTheDocument();
    await document.fonts.ready;
    const name = bar()?.querySelector("h1 span.truncate") as HTMLElement;
    expect(name.textContent).toBe("Keel");
    expect(name.scrollWidth).toBeLessThanOrEqual(name.clientWidth);
  });

  it("keeps the padding of the button around the name", async () => {
    seed();
    await page.viewport(1280, 800);
    await renderApp("/projects/p1/list");
    await expect.element(switcher()).toBeInTheDocument();
    await document.fonts.ready;
    const button = switcher().element().getBoundingClientRect();
    const name = (bar()?.querySelector("h1 span.truncate") as HTMLElement).getBoundingClientRect();
    const title = (bar()?.querySelector("h1") as HTMLElement).getBoundingClientRect();
    expect(name.left - button.left).toBeGreaterThanOrEqual(8);
    expect(button.right - name.right).toBeGreaterThanOrEqual(8);
    expect(button.left).toBeGreaterThanOrEqual(title.left);
    expect(button.right).toBeLessThanOrEqual(title.right);
  });

  it("truncates a long name at 1024 px and keeps the bar's actions in view", async () => {
    seed("A project whose name is far too long to fit in the header bar of a narrow window ".repeat(3));
    await renderApp("/projects/p1/list");
    await expect.element(heading()).toBeInTheDocument();
    const element = bar() as HTMLElement;
    expect(element.scrollWidth).toBeLessThanOrEqual(element.clientWidth);
    const name = element.querySelector("h1 span.truncate") as HTMLElement;
    expect(name.scrollWidth).toBeGreaterThan(name.clientWidth);
    expect(getComputedStyle(name).textOverflow).toBe("ellipsis");
    const slot = element.querySelector("[data-slot=header-actions]") as HTMLElement;
    expect(
      (element.querySelector("h1") as HTMLElement).getBoundingClientRect().right,
    ).toBeLessThanOrEqual(slot.getBoundingClientRect().left);
    expect(slot.getBoundingClientRect().right).toBeLessThanOrEqual(element.getBoundingClientRect().right);
  });
});
