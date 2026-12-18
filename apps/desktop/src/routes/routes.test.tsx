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
import { LAST_OPEN_KEY } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, person, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { routerOptions } from "./router";
import { rootRouteOptions } from "./root";

function withProjects(shell: ReturnType<typeof installMockCore>) {
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
}

beforeEach(async () => {
  // Wide enough for the sidebar, which the stylesheet hides below the `md` breakpoint.
  await page.viewport(1280, 800);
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

describe("/", () => {
  it("shows the empty workspace state when nothing is remembered and there are no projects", async () => {
    installMockCore();
    const { router } = await renderApp("/");
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");
  });

  it("asks for a project when nothing is remembered and the workspace has projects", async () => {
    withProjects(installMockCore());
    const { router } = await renderApp("/");
    await expect.element(page.getByText("No project open", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");
  });

  it("redirects to the project and the view that were open last", async () => {
    withProjects(installMockCore());
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "p2", view: "board" }));
    const { router } = await renderApp("/");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Website", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Board", exact: true }))
      .toHaveAttribute("aria-current", "page");
    expect(router.state.location.pathname).toBe("/projects/p2/board");
  });

  it("redirects to the calendar when that was open last", async () => {
    withProjects(installMockCore());
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "p2", view: "calendar" }));
    const { router } = await renderApp("/");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Website", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Calendar", exact: true }))
      .toHaveAttribute("aria-current", "page");
    expect(router.state.location.pathname).toBe("/projects/p2/calendar");
  });

  it("redirects to the Gantt chart when that was open last", async () => {
    withProjects(installMockCore());
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "p2", view: "gantt" }));
    const { router } = await renderApp("/");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Website", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Gantt", exact: true }))
      .toHaveAttribute("aria-current", "page");
    expect(router.state.location.pathname).toBe("/projects/p2/gantt");
  });

  it("redirects to the list view when that was open last", async () => {
    withProjects(installMockCore());
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "p1", view: "list" }));
    const { router } = await renderApp("/");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Keel", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("ignores a remembered value it cannot read", async () => {
    installMockCore();
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "p1", view: "timeline" }));
    const { router } = await renderApp("/");
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");
  });

  it("forgets a remembered project that no longer exists instead of redirecting to it again", async () => {
    installMockCore();
    window.localStorage.setItem(LAST_OPEN_KEY, JSON.stringify({ projectId: "gone", view: "list" }));
    const { router } = await renderApp("/");
    await expect.element(page.getByText("Project not found", { exact: true })).toBeInTheDocument();
    await expect.poll(() => window.localStorage.getItem(LAST_OPEN_KEY)).toBeNull();

    await page.getByRole("link", { name: "Back to start", exact: true }).click();
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");
  });
});

describe("the project routes", () => {
  it("remembers the project and the view that are open", async () => {
    withProjects(installMockCore());
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Keel", exact: true }))
      .toBeInTheDocument();
    await expect
      .poll(() => window.localStorage.getItem(LAST_OPEN_KEY))
      .toBe(JSON.stringify({ projectId: "p1", view: "list" }));

    await page.getByRole("link", { name: "WEB Website", exact: true }).click();
    await expect
      .poll(() => window.localStorage.getItem(LAST_OPEN_KEY))
      .toBe(JSON.stringify({ projectId: "p2", view: "list" }));
  });

  it("shows the board of the project, here without a workflow to draw columns from", async () => {
    withProjects(installMockCore());
    await renderApp("/projects/p1/board");
    await expect.element(page.getByText("No workflow", { exact: true })).toBeInTheDocument();
  });

  it("reaches the settings of the project from its header, and the project from there", async () => {
    const shell = installMockCore();
    withProjects(shell);
    shell.state.fields.push(field("f1", "Severity", "text"));
    const { router } = await renderApp("/projects/p1/board");
    await page.getByRole("link", { name: "Project settings", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Settings", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Keel", exact: true }))
      .toHaveAttribute("href", "/projects/p1/list");
    expect(router.state.location.pathname).toBe("/projects/p1/settings");
    await expect.element(page.getByRole("switch", { name: "Enable Severity", exact: true })).toBeInTheDocument();

    await page.getByRole("link", { name: "Keel", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Keel", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("says when the project does not exist", async () => {
    withProjects(installMockCore());
    await renderApp("/projects/nope/list");
    await expect.element(page.getByText("Project not found", { exact: true })).toBeInTheDocument();
    expect(window.localStorage.getItem(LAST_OPEN_KEY)).toBeNull();
  });
});

describe("the New item button of the project toolbar", () => {
  it.each(["list", "board"])(
    "is disabled on the %s of a read-only workspace and opens nothing",
    async (view) => {
      const shell = installMockCore({ readOnly: true });
      withProjects(shell);
      await renderApp(`/projects/p1/${view}`);
      const button = page.getByRole("button", { name: "New item", exact: true });
      await expect.element(button).toBeDisabled();

      (button.element() as HTMLElement).click();
      await new Promise((resolve) => setTimeout(resolve, 100));
      expect(document.querySelector('[role="dialog"]')).toBeNull();
      expect(shell.callsOf("core_execute")).toEqual([]);
    },
  );

  it.each(["list", "board"])("is enabled on the %s of a writable workspace and opens the dialog", async (view) => {
    withProjects(installMockCore());
    await renderApp(`/projects/p1/${view}`);
    const button = page.getByRole("button", { name: "New item", exact: true });
    await expect.element(button).toBeEnabled();
    await button.click();
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
  });
});

describe("the other routes", () => {
  it.each([
    ["/search", "Search"],
    ["/activity", "Activity"],
    ["/trash", "Trash"],
    ["/settings", "General"],
    ["/settings/appearance", "Settings"],
  ])("renders %s as a page inside the shell", async (path, title) => {
    installMockCore();
    await renderApp(path);
    await expect
      .element(page.getByRole("heading", { level: 1, name: title, exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  });

  it("shows the not-found page for an unknown route, inside the shell", async () => {
    installMockCore();
    await renderApp("/no/such/page");
    await expect.element(page.getByText("Page not found", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  });
});

describe("the settings routes", () => {
  it("reaches the workflows and a workflow from the Settings link of the sidebar", async () => {
    const shell = installMockCore();
    const project = node("p1", "project", "KEEL", "Keel");
    project.workflow = "w1";
    shell.state.projects.push(project);
    shell.state.workflows.push(
      workflow("w1", [
        { id: "s1", name: "To do", category: "todo", color: "#6b7280" },
        { id: "s2", name: "Done", category: "done", color: "#22c55e" },
      ]),
    );
    const { router } = await renderApp("/");
    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "General", exact: true }))
      .toBeInTheDocument();

    await page.getByRole("link", { name: "Workflows", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Workflows", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/workflows");

    await page.getByRole("link", { name: "Default", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Default", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/workflows/w1");
  });

  it("reaches the custom fields and a field from the Settings link of the sidebar", async () => {
    const shell = installMockCore();
    shell.state.fields.push(field("f1", "Severity", "single_select", ["Low", "High"]));
    const { router } = await renderApp("/");
    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await page.getByRole("link", { name: "Custom fields", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Custom fields", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/fields");

    await page.getByRole("link", { name: "Severity", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Severity", exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/fields/f1");
  });

  it("reaches the people from the Settings link of the sidebar", async () => {
    const shell = installMockCore();
    shell.state.people.push(person("u1", "Ada Lovelace"));
    const { router } = await renderApp("/");
    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await page.getByRole("link", { name: "People", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "People", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("listitem").filter({ hasText: "Ada Lovelace" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/people");
  });
});

describe("the error boundary", () => {
  it("renders the error of a route that throws, not a blank window", async () => {
    installMockCore();
    vi.spyOn(console, "error").mockImplementation(() => {});
    const root = createRootRoute(rootRouteOptions);
    const boom = createRoute({
      getParentRoute: () => root,
      path: "/boom",
      component: () => {
        throw new Error("the page broke");
      },
    });
    const router = createRouter({
      ...routerOptions,
      routeTree: root.addChildren([boom]),
      history: createMemoryHistory({ initialEntries: ["/boom"] }),
    });
    await renderWithCore(<App router={router} />);

    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("Something went wrong", { exact: true }))
      .toBeInTheDocument();
    await expect.element(alert.getByText("the page broke", { exact: true })).toBeInTheDocument();
    // The shell around the page still works.
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  });
});
