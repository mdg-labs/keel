import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { execute } from "@/lib/core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { SIDEBAR_OPEN_KEY } from "./device-state";
import { renderApp } from "./render-app";

/** Holds the answers of a call, keyed as in `state.gates`, until the returned function runs. */
function hold(shell: ReturnType<typeof installMockCore>, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

function withProjects(shell: ReturnType<typeof installMockCore>) {
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
}

function sidebar() {
  return document.querySelector("[data-slot=sidebar]");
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
  document.documentElement.classList.remove("dark");
  document.documentElement.removeAttribute("data-brand");
});

describe("the workspace", () => {
  it("shows a loading state until the workspace answers, then the shell with its name", async () => {
    const shell = installMockCore();
    const release = hold(shell, "workspace_info");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .toBeInTheDocument();
    expect(sidebar()).toBeNull();
    release();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows the typed error of the workspace and retries starting, which succeeds once the cause is gone", async () => {
    const shell = installMockCore();
    shell.state.startupError = {
      kind: "startup",
      message: "the workspace is held by another process",
    };
    await renderApp();
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("the workspace is held by another process", { exact: true }))
      .toBeInTheDocument();
    expect(sidebar()).toBeNull();

    // The cause is still there: the retry asks the shell to start again and fails again.
    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .poll(() => shell.calls.filter((call) => call.command === "workspace_info").length)
      .toBe(2);
    await expect
      .element(alert.getByText("the workspace is held by another process", { exact: true }))
      .toBeInTheDocument();
    expect(sidebar()).toBeNull();

    shell.state.startupFixed = true;
    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();

    // The first load only asks; every later one asks for a new start.
    const asked = shell.calls
      .filter((call) => call.command === "workspace_info")
      .map((call) => call.payload);
    expect(asked).toEqual([{ retry: false }, { retry: true }, { retry: true }]);
  });

  it("shows a failure that is not a typed error, a plain string from Tauri, as an error", async () => {
    const shell = installMockCore();
    shell.state.failNext.set("workspace_info", () => {
      // Tauri rejects an unknown command or a refused argument with a string.
      throw "command workspace_info not found";
    });
    await renderApp();
    await expect
      .element(
        page.getByText("The app could not run the command: command workspace_info not found", {
          exact: true,
        }),
      )
      .toBeInTheDocument();
  });

  it("shows a rejected call, one that is an Error, as an error", async () => {
    const shell = installMockCore();
    shell.state.failNext.set("workspace_info", () => {
      throw new Error("the webview lost the shell");
    });
    await renderApp();
    await expect
      .element(
        page.getByText("The command did not finish: Error: the webview lost the shell", {
          exact: true,
        }),
      )
      .toBeInTheDocument();
  });

  it("says a workspace is read-only", async () => {
    installMockCore({ readOnly: true });
    await renderApp();
    await expect
      .element(page.getByText("This workspace is read-only", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
  });
});

describe("a workspace that closes while the app runs", () => {
  const closedAnswer = "the workspace was closed after a failed write and could not be opened again";

  /** A shell whose list of project `p1` shows `Task 1`, with the window open on it. */
  async function openList() {
    const shell = installMockCore();
    withProjects(shell);
    shell.state.items.push(node("i1", "task", "KEEL-1", "Task 1"));
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    return shell;
  }

  /** Closes the workspace and has every view ask again, as a change from elsewhere does. */
  async function close(shell: ReturnType<typeof installMockCore>) {
    shell.state.closed = true;
    await shell.emitChange();
  }

  const retryButton = () => page.getByRole("button", { name: "Try again", exact: true });

  it("shows the shell's error with a retry when a request is answered as a closed workspace", async () => {
    const shell = await openList();
    await close(shell);

    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect.element(alert.getByText(closedAnswer, { exact: true })).toBeInTheDocument();
    expect(sidebar()).toBeNull();
    await expect
      .element(page.getByText("The items could not be loaded", { exact: true }))
      .not.toBeInTheDocument();

    // Only the retry of the shell's error asks for a new start. The change that closed the
    // workspace names no entity, so it reads the workspace info again as well, without a retry.
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([
      { retry: false },
      { retry: false },
    ]);
    await retryButton().click();
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([
      { retry: false },
      { retry: false },
      { retry: true },
    ]);
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("asks every core query again after a retry, so no view shows an answer of the closed workspace", async () => {
    const shell = await openList();
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
    const before = {
      items: shell.callsOf("core_query:items").length,
      projects: shell.callsOf("core_query:list_projects").length,
    };

    // A command is the one request answered as closed, so every view still holds a good answer
    // of the workspace that has closed.
    shell.state.closed = true;
    await expect(
      execute({ type: "create_project", name: "Docs", key_prefix: "DOCS", workflow: null }),
    ).rejects.toMatchObject({ workspaceClosed: true });
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    // The reopened workspace answers differently from the closed one.
    shell.state.items[0].title = "Task 1, renamed";
    shell.state.projects[0].title = "Keel, renamed";
    await retryButton().click();

    await expect
      .element(page.getByRole("button", { name: "Task 1, renamed", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel, renamed", exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_query:items").length).toBeGreaterThan(before.items);
    expect(shell.callsOf("core_query:list_projects").length).toBeGreaterThan(before.projects);
  });

  it("shows the loading state while the retry runs and keeps the error when it fails again", async () => {
    const shell = await openList();
    await close(shell);
    await expect.element(page.getByRole("alert")).toBeInTheDocument();

    shell.state.reopenError = { kind: "startup", message: "the workspace is held by another process" };
    const release = hold(shell, "workspace_info");
    await retryButton().click();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    release();

    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("the workspace is held by another process", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    expect(sidebar()).toBeNull();

    shell.state.reopenError = null;
    await retryButton().click();
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([
      { retry: false },
      { retry: false },
      { retry: true },
      { retry: true },
    ]);
  });

  it("shows the shell's error when a command is answered as a closed workspace", async () => {
    const shell = await openList();
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
    shell.state.closed = true;
    await expect(
      execute({ type: "create_project", name: "Docs", key_prefix: "DOCS", workflow: null }),
    ).rejects.toMatchObject({ workspaceClosed: true });
    await expect
      .element(page.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
  });
});

describe("the sidebar projects", () => {
  it("lists the projects of the workspace under its name", async () => {
    const shell = installMockCore();
    withProjects(shell);
    await renderApp();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    const keel = page.getByRole("link", { name: "KEEL Keel", exact: true });
    const website = page.getByRole("link", { name: "WEB Website", exact: true });
    await expect.element(keel).toBeInTheDocument();
    await expect.element(website).toBeInTheDocument();
    expect(keel.element().getAttribute("href")).toBe("/projects/p1/list");
    expect(website.element().getAttribute("href")).toBe("/projects/p2/list");
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
  });

  it("shows a loading state, then the empty state", async () => {
    const shell = installMockCore();
    const release = hold(shell, "core_query:list_projects");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Loading projects", exact: true }).first())
      .toBeInTheDocument();
    expect(document.querySelector("[data-slot=sidebar-menu-skeleton]")).not.toBeNull();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
    release();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=sidebar-menu-skeleton]")).toBeNull();
  });

  it("shows an error with a retry, never an empty list, when the projects cannot be loaded", async () => {
    const shell = installMockCore();
    withProjects(shell);
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is rebuilding" }),
    );
    await renderApp();
    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("The projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("the index is rebuilding", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();

    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("shows an error, never an empty list, when the core answers with another kind of result", async () => {
    const shell = installMockCore();
    shell.state.wrongAnswer = { type: "items", value: { rows: [], total: 0 } };
    await renderApp();
    await expect
      .element(page.getByText("The projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
  });

  it("loads the projects again when the core reports a change", async () => {
    const shell = installMockCore();
    const view = await renderApp();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();

    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await shell.emitChange([{ type: "project", id: "p1" }]);
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await view.unmount();
  });

  it("marks the open project and moves the mark when another one opens", async () => {
    const shell = installMockCore();
    withProjects(shell);
    await renderApp("/projects/p2/board");
    const keel = page.getByRole("link", { name: "KEEL Keel", exact: true });
    const website = page.getByRole("link", { name: "WEB Website", exact: true });
    await expect.element(website).toHaveAttribute("aria-current", "page");
    await expect.element(website).toHaveAttribute("data-active", "true");
    await expect.element(keel).not.toHaveAttribute("aria-current");
    await expect.element(keel).toHaveAttribute("data-active", "false");

    await keel.click();
    await expect.element(keel).toHaveAttribute("aria-current", "page");
    await expect.element(website).not.toHaveAttribute("aria-current");
  });
});

describe("the sidebar navigation", () => {
  it("links to search, activity, trash and settings and marks the open one", async () => {
    installMockCore();
    await renderApp("/trash");
    for (const [name, href] of [
      ["Search", "/search"],
      ["Activity", "/activity"],
      ["Trash", "/trash"],
      ["Settings", "/settings"],
    ] as const) {
      const link = page.getByRole("link", { name, exact: true });
      await expect.element(link).toBeInTheDocument();
      expect(link.element().getAttribute("href")).toBe(href);
    }
    await expect
      .element(page.getByRole("link", { name: "Trash", exact: true }))
      .toHaveAttribute("aria-current", "page");
    await expect
      .element(page.getByRole("link", { name: "Search", exact: true }))
      .not.toHaveAttribute("aria-current");

    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "General", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(
        page
          .elementLocator(document.querySelector("[data-slot=sidebar]") as HTMLElement)
          .getByRole("link", { name: "Settings", exact: true }),
      )
      .toHaveAttribute("aria-current", "page");
  });

  it("marks settings for a page below it", async () => {
    installMockCore();
    await renderApp("/settings/appearance");
    await expect
      .element(page.getByRole("link", { name: "Settings", exact: true }))
      .toHaveAttribute("aria-current", "page");
  });
});

describe("the collapse state", () => {
  it("starts expanded, collapses from the trigger and stays collapsed after a reload", async () => {
    installMockCore();
    const first = await renderApp();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    expect(sidebar()?.getAttribute("data-state")).toBe("expanded");

    await page.getByRole("button", { name: "Toggle Sidebar" }).click();
    expect(sidebar()?.getAttribute("data-state")).toBe("collapsed");
    expect(window.localStorage.getItem(SIDEBAR_OPEN_KEY)).toBe("false");

    // A reload mounts the app anew over the same device-local storage.
    await first.unmount();
    clearMocks();
    installMockCore();
    await renderApp();
    await expect.element(page.getByRole("button", { name: "Toggle Sidebar" })).toBeInTheDocument();
    expect(sidebar()?.getAttribute("data-state")).toBe("collapsed");

    await page.getByRole("button", { name: "Toggle Sidebar" }).click();
    expect(sidebar()?.getAttribute("data-state")).toBe("expanded");
    expect(window.localStorage.getItem(SIDEBAR_OPEN_KEY)).toBe("true");
  });
});

describe("the theme", () => {
  it("renders in the light and the dark theme through the class on the root element", async () => {
    installMockCore();
    await renderApp();
    const group = page.getByRole("group", { name: "Theme" });
    await expect.element(group).toBeInTheDocument();

    await group.getByRole("button", { name: "Dark theme" }).click();
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();

    await group.getByRole("button", { name: "Light theme" }).click();
    expect(document.documentElement.classList.contains("dark")).toBe(false);
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  });
});

describe("the brand colour", () => {
  it("is chosen from the picker beside the theme switch and applies to the whole window", async () => {
    installMockCore();
    await renderApp();
    const picker = page.getByRole("button", { name: "Brand colour", exact: true });
    await expect.element(picker).toBeInTheDocument();
    const foot = sidebar()?.querySelector("[data-slot=sidebar-footer]");
    expect(foot?.contains(picker.element())).toBe(true);
    expect(foot?.contains(page.getByRole("group", { name: "Theme" }).element())).toBe(true);
    expect(document.documentElement.hasAttribute("data-brand")).toBe(false);

    await picker.click();
    await page.getByRole("menuitemradio", { name: "Indigo", exact: true }).click();
    expect(document.documentElement.getAttribute("data-brand")).toBe("indigo");
    expect(window.localStorage.getItem("keel.brand")).toBe("indigo");
  });
});

describe("the read-only banner", () => {
  const banner = () => page.getByText("This workspace is read-only", { exact: true });

  it("is shown above the routed content of a read-only workspace", async () => {
    installMockCore({ readOnly: true });
    await renderApp();
    await expect.element(banner()).toBeInTheDocument();
    await expect
      .element(page.getByText(/It was written by a newer version of Keel/))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
  });

  it("is absent for a writable workspace", async () => {
    installMockCore();
    await renderApp();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    await expect.element(banner()).not.toBeInTheDocument();
  });

  it("is absent while the workspace is loading", async () => {
    const shell = installMockCore({ readOnly: true });
    const release = hold(shell, "workspace_info");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .toBeInTheDocument();
    await expect.element(banner()).not.toBeInTheDocument();
    release();
    await expect.element(banner()).toBeInTheDocument();
  });

  it("is absent when the workspace could not be opened", async () => {
    const shell = installMockCore({ readOnly: true });
    shell.state.startupError = { kind: "startup", message: "the workspace is held by another process" };
    await renderApp();
    await expect
      .element(page.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect.element(banner()).not.toBeInTheDocument();
  });
});

describe("a workspace that another process made read-only", () => {
  const banner = () => page.getByText("This workspace is read-only", { exact: true });
  const newProject = () => page.getByRole("button", { name: "New project", exact: true });

  it("shows the notice and disables the write controls when a change that names no entity arrives", async () => {
    const shell = installMockCore();
    withProjects(shell);
    await renderApp("/");
    await expect.element(newProject()).toBeEnabled();
    await expect.element(banner()).not.toBeInTheDocument();
    expect(shell.callsOf("workspace_info")).toHaveLength(1);

    // A newer Keel migrated the workspace: the shell announces it as a change without entities.
    shell.state.workspaces[0].read_only = true;
    await shell.emitChange();
    await expect.element(banner()).toBeInTheDocument();
    await expect.element(newProject()).toBeDisabled();

    // A command is not even sent.
    await expect(execute({ type: "rename_project", id: "p1", name: "Changed" })).rejects.toMatchObject({
      readOnly: true,
    });
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("does not read the workspace info again for a change that names entities", async () => {
    const shell = installMockCore();
    withProjects(shell);
    await renderApp("/");
    await expect.element(newProject()).toBeEnabled();
    shell.state.workspaces[0].read_only = true;
    await shell.emitChange([{ type: "project", id: "p1" }]);
    await expect
      .poll(() => shell.callsOf("core_query:list_projects").length)
      .toBeGreaterThan(1);
    expect(shell.callsOf("workspace_info")).toHaveLength(1);
    await expect.element(banner()).not.toBeInTheDocument();
  });
});

describe("the Keel mark", () => {
  const marks = () =>
    [...document.querySelectorAll("[data-slot=keel-mark]")].map((mark) => ({
      size: mark.getAttribute("width"),
      inSidebar: sidebar()?.contains(mark) ?? false,
    }));

  it("shows at 40 px on the start-up screen, then at 20 px in the sidebar before the switcher", async () => {
    const shell = installMockCore();
    const release = hold(shell, "workspace_info");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .toBeInTheDocument();
    expect(marks()).toEqual([{ size: "40", inSidebar: false }]);

    release();
    const switcher = page.getByRole("button", { name: "My workspace", exact: true });
    await expect.element(switcher).toBeInTheDocument();
    expect(marks()).toEqual([{ size: "20", inSidebar: true }]);
    const mark = document.querySelector("[data-slot=keel-mark]");
    const position = mark?.compareDocumentPosition(switcher.element()) ?? 0;
    expect(position & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("shows at 40 px above the error of a workspace that could not be opened", async () => {
    const shell = installMockCore();
    shell.state.startupError = {
      kind: "startup",
      message: "the workspace is held by another process",
    };
    await renderApp();
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    expect(marks()).toEqual([{ size: "40", inSidebar: false }]);
  });
});
