// The rows, the hairlines and the layout's columns come from the stylesheet, and the navigation
// switches position at the `lg` breakpoint, so the tests set the window's width.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { MenuItem } from "@/components/ui/menu";
import { Switch } from "@/components/ui/switch";
import { renderApp } from "@/features/shell/render-app";
import { BRAND_STORAGE_KEY } from "@/lib/brand";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, workflow } from "@/test/mock-core";
import { SettingsPage } from "./settings-page";
import { SettingsRow } from "./settings-row";
import { SettingsSection } from "./settings-section";

beforeEach(async () => {
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
  document.documentElement.className = "";
  document.documentElement.removeAttribute("data-brand");
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/** Renders `ui` as the only route of a router, which a link row needs to build its address. */
async function renderInRouter(ui: React.ReactNode) {
  const router = createRouter({
    routeTree: createRootRoute({ component: () => ui }),
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  await render(<RouterProvider router={router} />);
}

const rect = (element: Element) => element.getBoundingClientRect();
const style = (element: Element) => getComputedStyle(element);

describe("SettingsRow", () => {
  it("shows the name and the description on the left and the control on the right", async () => {
    await renderInRouter(
      <SettingsSection description="One sentence." title="Notifications">
        <SettingsRow
          control={<Switch aria-label="Enable sounds" />}
          description="Plays a sound when a change arrives."
          name="Sounds"
        />
      </SettingsSection>,
    );
    const row = document.querySelector("[data-slot=settings-row]") as HTMLElement;
    const name = page.getByText("Sounds", { exact: true }).element();
    const description = page.getByText("Plays a sound when a change arrives.").element();
    const control = page.getByRole("switch", { name: "Enable sounds" }).element();

    expect(rect(row).height).toBeGreaterThanOrEqual(44);
    expect(style(name).fontSize).toBe("13px");
    expect(style(name).fontWeight).toBe("500");
    expect(style(description).fontSize).toBe("12px");
    expect(rect(name).left).toBeLessThan(rect(control).left);
    expect(rect(control).right).toBeLessThanOrEqual(rect(row).right);
    expect(style(description).color).not.toBe(style(name).color);
  });

  it("opens the \"…\" menu of a row with a menu, named after the row", async () => {
    const onRename = vi.fn();
    await renderInRouter(
      <SettingsSection title="Lists">
        <SettingsRow
          description="A list of things."
          menu={<MenuItem onClick={onRename}>Rename</MenuItem>}
          name="Backlog"
        />
      </SettingsSection>,
    );
    await page.getByRole("button", { name: "Backlog actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
    expect(onRename).toHaveBeenCalledOnce();
  });

  it("makes the whole row a link when it has a target, with no control", async () => {
    await renderInRouter(
      <SettingsSection title="Pages">
        <SettingsRow description="Where the people are." name="People" to="/settings/people" />
      </SettingsSection>,
    );
    const link = page.getByRole("link", { name: "People Where the people are.", exact: true });
    await expect.element(link).toHaveAttribute("href", "/settings/people");
    const row = document.querySelector("[data-slot=settings-row]") as HTMLElement;
    expect(rect(link.element()).height).toBe(rect(row).height);
    expect(rect(link.element()).width).toBe(rect(row).width);
    expect(row.querySelector("[data-slot=settings-row-control]")).toBeNull();
  });

  it("makes the name a link on a row that also has a control and a menu, and keeps both usable", async () => {
    const onRename = vi.fn();
    const onSwitch = vi.fn();
    await renderInRouter(
      <SettingsSection title="Fields">
        <SettingsRow
          control={<Switch aria-label="Enable Severity" onCheckedChange={onSwitch} />}
          description="Text · Required"
          menu={<MenuItem onClick={onRename}>Rename</MenuItem>}
          name="Severity"
          params={{ fieldId: "f1" }}
          to="/settings/fields/$fieldId"
        />
      </SettingsSection>,
    );
    const row = document.querySelector("[data-slot=settings-row]") as HTMLElement;
    const link = page.getByRole("link", { name: "Severity", exact: true });
    await expect.element(link).toHaveAttribute("href", "/settings/fields/f1");
    await expect.element(link).toHaveAccessibleDescription("Text · Required");
    // The link covers the row, and the control and the menu sit above it.
    expect(getComputedStyle(link.element(), "::after").position).toBe("absolute");
    expect(row.querySelector("[data-slot=settings-row-control]")?.contains(page.getByRole("switch").element())).toBe(true);
    await page.getByRole("switch", { name: "Enable Severity" }).click();
    expect(onSwitch).toHaveBeenCalledOnce();
    await page.getByRole("button", { name: "Severity actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
    expect(onRename).toHaveBeenCalledOnce();
  });

  it("puts a disabled row's control out of reach and mutes its name", async () => {
    const onChange = vi.fn();
    await renderInRouter(
      <SettingsSection title="Synchronisation">
        <SettingsRow
          control={<Switch aria-label="Enable sync" onCheckedChange={onChange} />}
          description="Not available in a read-only workspace."
          disabled
          name="Sync"
        />
        <SettingsRow description="Open the page." disabled name="Page" to="/settings/people" />
        <SettingsRow control={<Switch aria-label="Enable sounds" />} name="Sounds" />
      </SettingsSection>,
    );
    const rows = document.querySelectorAll("[data-slot=settings-row]");
    expect(rows[0].hasAttribute("data-disabled")).toBe(true);
    expect(rows[2].hasAttribute("data-disabled")).toBe(false);
    expect(rows[0].querySelector("[data-slot=settings-row-control]")?.hasAttribute("inert")).toBe(true);
    expect(rows[2].querySelector("[data-slot=settings-row-control]")?.hasAttribute("inert")).toBe(false);
    expect(style(page.getByText("Sync", { exact: true }).element()).color).toBe(
      style(page.getByText("Not available in a read-only workspace.").element()).color,
    );
    // A disabled row that points somewhere is not a link, and its text stays readable.
    await expect.element(page.getByRole("link", { name: /Page/ })).not.toBeInTheDocument();
    await expect.element(page.getByText("Open the page.")).toBeVisible();
    expect(onChange).not.toHaveBeenCalled();
  });
});

describe("SettingsSection and SettingsPage", () => {
  it("draw a titled page, titled sections and one hairline between rows of a bordered group", async () => {
    await renderInRouter(
      <SettingsPage description="The page sentence." title="General">
        <SettingsSection description="The section sentence." title="Appearance">
          <SettingsRow name="First" />
          <SettingsRow name="Second" />
          <SettingsRow name="Third" />
        </SettingsSection>
      </SettingsPage>,
    );
    await expect.element(page.getByText("General", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "General" })).not.toBeInTheDocument();
    await expect.element(page.getByRole("heading", { level: 2, name: "Appearance" })).toBeInTheDocument();
    await expect.element(page.getByRole("region", { name: "Appearance" })).toBeInTheDocument();
    await expect.element(page.getByText("The section sentence.")).toBeInTheDocument();

    const group = page.getByRole("list").element();
    expect(style(group).borderTopWidth).toBe("1px");
    expect(style(group).borderTopColor).toBe(style(group).borderLeftColor);
    const rows = [...group.querySelectorAll("[data-slot=settings-row]")];
    expect(rows.map((row) => style(row).borderBottomWidth)).toEqual(["1px", "1px", "0px"]);
  });
});

describe("SettingsSection with an action", () => {
  it("draws the action at the right end of the title line", async () => {
    await renderInRouter(
      <SettingsSection action={<button type="button">Add status</button>} description="One sentence." title="Statuses">
        <SettingsRow name="First" />
      </SettingsSection>,
    );
    const action = page.getByRole("button", { name: "Add status", exact: true }).element();
    const title = page.getByRole("heading", { level: 2, name: "Statuses" }).element();
    expect(rect(action).left).toBeGreaterThan(rect(title).right);
    expect(rect(action).top).toBeLessThan(rect(title).bottom);
  });
});

describe("the settings layout", () => {
  function layoutParts() {
    return {
      nav: document.querySelector("[data-slot=settings-nav]") as HTMLElement,
      column: document.querySelector("[data-slot=reading-column]") as HTMLElement,
      outer: document.querySelector("[data-slot=settings-layout] [data-slot=reading-page]") as HTMLElement,
    };
  }

  it("puts the navigation beside a 720 px page column from a window width of 1024 px", async () => {
    installMockCore();
    await page.viewport(1024, 800);
    await renderApp("/settings");
    await expect.element(page.getByRole("heading", { level: 1, name: "General" })).toBeInTheDocument();
    const { nav, column, outer } = layoutParts();

    expect(rect(nav).width).toBe(200);
    expect(rect(nav).right).toBeLessThanOrEqual(rect(outer).left);
    expect(rect(nav).top).toBeLessThan(rect(column).bottom);
    expect(rect(column).width).toBeLessThanOrEqual(720);
    expect(style(outer).paddingLeft).toBe("32px");
    expect(style(outer).paddingTop).toBe("32px");
  });

  it("keeps the page column at 720 px in a wide window", async () => {
    installMockCore();
    await page.viewport(1600, 900);
    await renderApp("/settings");
    await expect.element(page.getByRole("heading", { level: 1, name: "General" })).toBeInTheDocument();
    expect(rect(layoutParts().column).width).toBe(720);
  });

  it("puts the navigation above the page below 1024 px", async () => {
    installMockCore();
    await page.viewport(900, 800);
    await renderApp("/settings");
    await expect.element(page.getByRole("heading", { level: 1, name: "General" })).toBeInTheDocument();
    const { nav, column } = layoutParts();
    expect(rect(nav).bottom).toBeLessThanOrEqual(rect(column).top);
  });

  it("reads workspace, Settings, then the page in the header bar, on a page and on a child route", async () => {
    const shell = installMockCore();
    shell.state.workflows.push(workflow("w1", [{ id: "s1", name: "To do", category: "todo", color: "#6b7280" }]));
    const crumbs = () =>
      [...document.querySelectorAll("[data-slot=header-bar] [data-slot=breadcrumb-item]")].map(
        (item) => item.textContent,
      );
    const { router } = await renderApp("/settings");
    await expect.element(page.getByRole("heading", { level: 1, name: "General" })).toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    expect(crumbs()).toEqual(["My workspace", "Settings", "General"]);

    await router.navigate({ to: "/settings/workflows/$workflowId", params: { workflowId: "w1" } });
    await expect.element(page.getByRole("heading", { level: 1, name: "Default" })).toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    expect(crumbs()).toEqual(["My workspace", "Settings", "Default"]);

    const header = document.querySelector("[data-slot=header-bar]") as HTMLElement;
    await page.elementLocator(header).getByRole("link", { name: "Settings", exact: true }).click();
    await expect.element(page.getByRole("heading", { level: 1, name: "General" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings");
  });

  it("lists General, Workflows, Custom fields and People as 32 px rows", async () => {
    installMockCore();
    await renderApp("/settings");
    const nav = page.elementLocator(layoutParts().nav);
    const links = [...layoutParts().nav.querySelectorAll("a")];
    expect(links.map((link) => link.textContent)).toEqual([
      "General",
      "Workflows",
      "Custom fields",
      "People",
    ]);
    for (const link of links) expect(rect(link).height).toBe(32);
    await expect.element(nav.getByRole("link", { name: "General", exact: true })).toHaveAttribute("aria-current", "page");
  });

  it("marks the current section with a brand-subtle background and a 2 px brand marker, also on a child route", async () => {
    const shell = installMockCore();
    shell.state.workflows.push(workflow("w1", [{ id: "s1", name: "To do", category: "todo", color: "#6b7280" }]));
    await renderApp("/settings/workflows/w1");
    const nav = page.elementLocator(layoutParts().nav);
    const current = nav.getByRole("link", { name: "Workflows", exact: true });
    const other = nav.getByRole("link", { name: "People", exact: true });
    const general = nav.getByRole("link", { name: "General", exact: true });
    await expect.element(current).toHaveAttribute("aria-current", "page");
    await expect.element(general).not.toHaveAttribute("aria-current");
    await expect.element(other).not.toHaveAttribute("aria-current");

    const marker = (element: Element) => getComputedStyle(element, "::before");
    expect(marker(current.element()).width).toBe("2px");
    expect(marker(current.element()).backgroundColor).not.toBe("rgba(0, 0, 0, 0)");
    expect(marker(other.element()).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    expect(style(current.element()).backgroundColor).not.toBe("rgba(0, 0, 0, 0)");
    expect(style(other.element()).backgroundColor).toBe("rgba(0, 0, 0, 0)");
  });

  it("keeps an unknown path under /settings inside the layout", async () => {
    installMockCore();
    await renderApp("/settings/no-such-page");
    await expect.element(page.getByText("This page is not available yet", { exact: true })).toBeInTheDocument();
    expect(layoutParts().nav).not.toBeNull();
    expect(layoutParts().nav.contains(page.getByText("General", { exact: true }).element())).toBe(true);
    await expect.element(page.getByRole("heading", { level: 1 })).toHaveLength(1);
  });

  it("renders the workflow list in the layout with its single h1 in the header bar", async () => {
    installMockCore();
    await renderApp("/settings/workflows");
    await expect.element(page.getByRole("heading", { level: 1, name: "Workflows", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { level: 1 })).toHaveLength(1);
    const header = document.querySelector("[data-slot=header-bar]") as HTMLElement;
    expect(header.contains(page.getByRole("heading", { level: 1 }).element())).toBe(true);
    expect(
      [...header.querySelectorAll("[data-slot=breadcrumb-item]")].map((item) => item.textContent),
    ).toEqual(["My workspace", "Settings", "Workflows"]);
    expect(layoutParts().column.querySelector("h1")).toBeNull();
  });
});

describe("General", () => {
  it("changes the theme from the Theme row, stored as the sidebar's switch stores it", async () => {
    installMockCore();
    await renderApp("/settings");
    const row = page.elementLocator(document.querySelector("[data-slot=settings-layout]") as HTMLElement);
    await row.getByRole("button", { name: "Dark theme", exact: true }).click();
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
    // The sidebar's own switch shows the same choice.
    await expect
      .element(page.elementLocator(document.querySelector("[data-slot=sidebar]") as HTMLElement).getByRole("button", { name: "Dark theme", exact: true }))
      .toHaveAttribute("aria-pressed", "true");
  });

  it("changes the brand colour from the Brand colour row, stored as the sidebar's picker stores it", async () => {
    installMockCore();
    await renderApp("/settings");
    const row = page.elementLocator(document.querySelector("[data-slot=settings-layout]") as HTMLElement);
    await row.getByRole("button", { name: "Brand colour", exact: true }).click();
    await page.getByRole("menuitemradio", { name: "Rose", exact: true }).click();
    expect(document.documentElement.getAttribute("data-brand")).toBe("rose");
    expect(window.localStorage.getItem(BRAND_STORAGE_KEY)).toBe("rose");
  });

  it("links to Workflows, Custom fields and People with today's sentences", async () => {
    installMockCore();
    const { router } = await renderApp("/settings");
    const expected = [
      ["Workflows", "Statuses and the workflows projects follow.", "/settings/workflows"],
      ["Custom fields", "The fields items can hold, and which projects have them.", "/settings/fields"],
      ["People", "The people of the workspace, and who you are.", "/settings/people"],
    ];
    for (const [name, sentence, path] of expected) {
      const link = page.getByRole("link", { name: `${name} ${sentence}`, exact: true });
      await expect.element(link).toHaveAttribute("href", path);
    }
    await page.getByRole("link", { name: /^People The people/ }).click();
    expect(router.state.location.pathname).toBe("/settings/people");
  });
});
