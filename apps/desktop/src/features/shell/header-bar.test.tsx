// The bar and the strips are sized by the stylesheet, and the sidebar is hidden below the `md`
// breakpoint, so the tests run with it in a viewport above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import {
  createMemoryHistory,
  createRoute,
  createRootRoute,
  createRouter,
} from "@tanstack/react-router";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import App from "@/App";
import { rootRouteOptions } from "@/routes/root";
import { routerOptions } from "@/routes/router";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { HeaderActions, PageHeader } from "./header-bar";
import { renderApp } from "./render-app";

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

const bar = () => document.querySelector<HTMLElement>("[data-slot=header-bar]");

/** Renders the app on a route tree of one test page, `/probe`, that draws `component`. */
async function renderProbe(component: () => ReactNode) {
  const root = createRootRoute(rootRouteOptions);
  const probe = createRoute({ getParentRoute: () => root, path: "/probe", component });
  const router = createRouter({
    ...routerOptions,
    routeTree: root.addChildren([probe]),
    history: createMemoryHistory({ initialEntries: ["/probe"] }),
  });
  return renderWithCore(<App router={router} />);
}

describe("the header bar", () => {
  it("is 44 px high with a hairline below and holds the toggle, the workspace and the page", async () => {
    installMockCore();
    await renderApp("/trash");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Trash", exact: true }))
      .toBeInTheDocument();
    const element = bar();
    expect(element).not.toBeNull();
    const style = getComputedStyle(element as HTMLElement);
    expect((element as HTMLElement).getBoundingClientRect().height).toBe(44);
    expect(style.borderBottomWidth).toBe("1px");
    expect(element?.querySelector("[data-sidebar=trigger]")).not.toBeNull();
    const crumbs = [...(element?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])].map(
      (item) => item.textContent,
    );
    expect(crumbs).toEqual(["My workspace", "Trash"]);
  });

  it("names the page as the heading of the document, once", async () => {
    installMockCore();
    await renderApp("/activity");
    const heading = page.getByRole("heading", { level: 1, name: "Activity", exact: true });
    await expect.element(heading).toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    expect(heading.element().closest("[data-slot=header-bar]")).not.toBeNull();
    expect(heading.element().getAttribute("aria-current")).toBe("page");
  });

  it("shows a page that draws its own heading as text, not as a second heading", async () => {
    installMockCore();
    await renderApp("/settings/people");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "People", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    const last = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])].pop();
    expect(last?.textContent).toBe("People");
  });

  it("gives the toggle a tooltip that names it and its shortcut", async () => {
    installMockCore();
    await renderApp("/");
    const toggle = page.getByRole("button", { name: "Toggle Sidebar", exact: true });
    await expect.element(toggle).toBeInTheDocument();
    await toggle.hover();
    await expect.poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent).toBe(
      "Toggle sidebarCtrlB",
    );
  });

  it("draws the actions a page gives it on the right, and takes them back with the page", async () => {
    installMockCore();
    await renderProbe(() => (
      <>
        <PageHeader name="Probe" />
        <HeaderActions>
          <button type="button">Probe action</button>
        </HeaderActions>
      </>
    ));
    const action = page.getByRole("button", { name: "Probe action", exact: true });
    await expect.element(action).toBeInTheDocument();
    const slot = action.element().closest("[data-slot=header-actions]");
    expect(slot).not.toBeNull();
    expect(slot?.closest("[data-slot=header-bar]")).toBe(bar());
    const barBox = (bar() as HTMLElement).getBoundingClientRect();
    expect(action.element().getBoundingClientRect().right).toBeGreaterThan(barBox.right - 80);
  });

  it("draws a parent between the workspace and the page as a link to it", async () => {
    installMockCore();
    await renderProbe(() => <PageHeader name="Probe" parent={{ name: "Settings", to: "/settings" }} />);
    await expect.element(page.getByRole("heading", { level: 1, name: "Probe", exact: true })).toBeInTheDocument();
    const crumbs = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])];
    expect(crumbs.map((item) => item.textContent)).toEqual(["My workspace", "Settings", "Probe"]);
    expect(crumbs[1].querySelector("a")?.getAttribute("href")).toBe("/settings");
    expect(crumbs[2].querySelector("a")).toBeNull();
  });

  it("draws a parent that names a route with parameters from its own params, not the location's", async () => {
    installMockCore();
    await renderProbe(() => (
      <PageHeader
        name="Probe"
        parent={{ name: "Keel", to: "/projects/$projectId/list", params: { projectId: "p9" } }}
      />
    ));
    await expect.element(page.getByRole("heading", { level: 1, name: "Probe", exact: true })).toBeInTheDocument();
    const crumbs = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])];
    expect(crumbs[1].querySelector("a")?.getAttribute("href")).toBe("/projects/p9/list");
  });

  it("shows only the workspace on a route that names no page", async () => {
    installMockCore();
    await renderProbe(() => <p>A page without a name</p>);
    await expect.element(page.getByText("A page without a name", { exact: true })).toBeInTheDocument();
    const crumbs = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])].map(
      (item) => item.textContent,
    );
    expect(crumbs).toEqual(["My workspace"]);
    expect(document.querySelector("h1")).toBeNull();
  });
});

describe("the notices under the header bar", () => {
  it("is a full-width strip right under the bar, in the colour of a warning", async () => {
    installMockCore({ readOnly: true });
    await renderApp("/trash");
    const text = page.getByText("This workspace is read-only", { exact: true });
    await expect.element(text).toBeInTheDocument();
    const strip = text.element().closest("[data-slot=alert]") as HTMLElement;
    expect(strip).not.toBeNull();
    expect(strip.previousElementSibling).toBe(bar());
    const inset = (bar() as HTMLElement).parentElement as HTMLElement;
    expect(strip.getBoundingClientRect().width).toBe(inset.getBoundingClientRect().width);
    expect(getComputedStyle(strip).borderLeftWidth).toBe("0px");
    expect(getComputedStyle(strip).borderBottomWidth).toBe("1px");
  });
});
