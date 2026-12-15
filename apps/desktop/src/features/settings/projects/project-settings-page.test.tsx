// The header bar is sized by the stylesheet, and the sidebar is hidden below the `md` breakpoint,
// so the tests run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { createMemoryHistory, createRootRoute, createRoute, createRouter } from "@tanstack/react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import App from "@/App";
import { rootRouteOptions } from "@/routes/root";
import { routerOptions } from "@/routes/router";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ProjectSettingsPage } from "./project-settings-page";

beforeEach(async () => {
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

/**
 * Renders the settings of the project `p1` on a route of a test tree whose location is `entry`.
 * The routes are `/probe`, which has no `projectId` among its params, and
 * `/projects/$projectId/probe`, which has one that is not the page's project; the page's own link
 * has to name its project itself, as the location cannot.
 */
async function renderSettingsAt(entry: string) {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  shell.state.projects.push(project);
  const root = createRootRoute(rootRouteOptions);
  const component = () => <ProjectSettingsPage projectId="p1" />;
  const routes = [
    createRoute({ getParentRoute: () => root, path: "/probe", component }),
    createRoute({ getParentRoute: () => root, path: "/projects/$projectId/probe", component }),
    createRoute({ getParentRoute: () => root, path: "/projects/$projectId/list", component: () => null }),
  ];
  const router = createRouter({
    ...routerOptions,
    routeTree: root.addChildren(routes),
    history: createMemoryHistory({ initialEntries: [entry] }),
  });
  await renderWithCore(<App router={router} />);
  await expect
    .element(page.getByRole("heading", { level: 1, name: "Settings", exact: true }))
    .toBeInTheDocument();
  return router;
}

describe("the parent link of the project settings page", () => {
  it("links the project's title to its own list when the location has no project", async () => {
    const router = await renderSettingsAt("/probe");
    expect(router.state.location.pathname).toBe("/probe");
    await expect
      .element(page.getByRole("link", { name: "Keel", exact: true }))
      .toHaveAttribute("href", "/projects/p1/list");
  });

  it("links the project's title to its own list when the location names another project", async () => {
    const router = await renderSettingsAt("/projects/p2/probe");
    expect(router.state.location.pathname).toBe("/projects/p2/probe");
    await expect
      .element(page.getByRole("link", { name: "Keel", exact: true }))
      .toHaveAttribute("href", "/projects/p1/list");
  });
});
