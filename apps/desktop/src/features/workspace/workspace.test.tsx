import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { ThemeProvider } from "@/components/theme-provider";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { WorkspaceScreen } from "./workspace-screen";

function renderScreen() {
  return renderWithCore(
    <ThemeProvider>
      <WorkspaceScreen />
    </ThemeProvider>,
  );
}

async function type(label: string, value: string) {
  await page.getByLabelText(label, { exact: true }).fill(value);
}

/** The list entry of an item, which holds its key and title next to its buttons. */
function row(text: string) {
  return page.getByRole("listitem").filter({ hasText: text });
}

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

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the workspace screen", () => {
  it("shows a loading state until the workspace answers, then the workspace and the person", async () => {
    const shell = installMockCore();
    const release = hold(shell, "workspace_info");
    await renderScreen();
    await expect
      .element(page.getByRole("status", { name: "Opening your workspace", exact: true }))
      .toBeInTheDocument();
    release();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "My workspace", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("Working as Me", { exact: true })).toBeInTheDocument();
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
    await renderScreen();
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("the workspace is held by another process", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("heading", { level: 1 })).not.toBeInTheDocument();

    // The cause is still there: the retry asks the shell to start again and fails again.
    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .poll(() => shell.calls.filter((call) => call.command === "workspace_info").length)
      .toBe(2);
    await expect
      .element(alert.getByText("the workspace is held by another process", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("heading", { level: 1 })).not.toBeInTheDocument();

    shell.state.startupFixed = true;
    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "My workspace", exact: true }))
      .toBeInTheDocument();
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
    await renderScreen();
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
    await renderScreen();
    await expect
      .element(
        page.getByText("The command did not finish: Error: the webview lost the shell", {
          exact: true,
        }),
      )
      .toBeInTheDocument();
  });

  it("says a workspace is read-only and offers no way to change it", async () => {
    installMockCore({ readOnly: true });
    await renderScreen();
    await expect
      .element(page.getByText("This workspace is read-only", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Create project", exact: true }))
      .not.toBeInTheDocument();
  });
});

describe("the projects", () => {
  it("shows a loading state, then the empty state", async () => {
    const shell = installMockCore();
    const release = hold(shell, "core_query:list_projects");
    await renderScreen();
    await expect
      .element(page.getByRole("status", { name: "Loading projects", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
    release();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading projects", exact: true }))
      .not.toBeInTheDocument();
  });

  it("creates a project and shows it in the list", async () => {
    const shell = installMockCore();
    await renderScreen();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();

    await type("Project name", "Website");
    await type("Project key", "WEB");
    await page.getByRole("button", { name: "Create project", exact: true }).click();

    await expect
      .element(page.getByRole("button", { name: "WEB Website", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
    await expect.element(page.getByLabelText("Project name", { exact: true })).toHaveValue("");
    expect(shell.calls.find((call) => call.command === "core_execute")?.payload).toEqual({
      command: { type: "create_project", name: "Website", key_prefix: "WEB" },
    });
  });

  it("shows the error of a refused project and keeps what was typed", async () => {
    const shell = installMockCore();
    await renderScreen();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: "invalid: the key prefix WEB is already used" }),
    );

    await type("Project name", "Website");
    await type("Project key", "WEB");
    await page.getByRole("button", { name: "Create project", exact: true }).click();

    await expect
      .element(page.getByText("The project was not created", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("invalid: the key prefix WEB is already used", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByLabelText("Project name", { exact: true })).toHaveValue("Website");
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
  });

  it("shows an error, never an empty list, when the projects cannot be loaded", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "WEB", "Website"));
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "storage: disk" }),
    );
    await renderScreen();

    await expect
      .element(page.getByText("The projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("storage: disk", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "WEB Website", exact: true }))
      .toBeInTheDocument();
  });

  it("shows an error, never an empty list, when the core answers with another kind of result", async () => {
    const shell = installMockCore();
    shell.state.wrongAnswer = { type: "items", value: { rows: [], total: 0 } };
    await renderScreen();

    await expect
      .element(page.getByText("The projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(
        page.getByText("The core answered list_projects with items, not projects", { exact: true }),
      )
      .toBeInTheDocument();
    await expect.element(page.getByText("No projects yet", { exact: true })).not.toBeInTheDocument();
  });

  it("loads the projects again when the core reports a change", async () => {
    const shell = installMockCore();
    await renderScreen();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();

    shell.state.projects.push(node("p9", "project", "ELSE", "From elsewhere"));
    await shell.emitChange([{ type: "project", id: "p9" }]);
    await expect
      .element(page.getByRole("button", { name: "ELSE From elsewhere", exact: true }))
      .toBeInTheDocument();
  });
});

describe("the items of a project", () => {
  async function openProject(shell: ReturnType<typeof installMockCore>) {
    shell.state.projects.push(node("p1", "project", "WEB", "Website"));
    await renderScreen();
    await page.getByRole("button", { name: "WEB Website", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 2, name: "Items of Website", exact: true }))
      .toBeInTheDocument();
  }

  it("asks for the items of the selected project only, with a loading and an empty state", async () => {
    const shell = installMockCore();
    await openProject(shell);
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    const query = shell.calls.find(
      (call) => call.command === "core_query" && JSON.stringify(call.payload).includes('"items"'),
    )?.payload as { query: unknown };
    expect(query.query).toEqual({
      type: "items",
      filter: {
        type: "and",
        value: [
          { type: "predicate", value: { type: "project", projects: ["p1"] } },
          { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
        ],
      },
      sort: [{ key: { type: "rank" } }],
      page: { limit: 1000 },
    });
  });

  it("says how many items there are when the page holds only some of them", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "First"), node("i2", "task", "WEB-2", "Second"));
    shell.state.itemsTotal = 1500;
    await openProject(shell);
    await expect
      .element(page.getByText("Showing the first 2 of 1500 items.", { exact: true }))
      .toBeInTheDocument();
    await expect.element(row("WEB-2 Second")).toBeInTheDocument();
  });

  it("says nothing of a page cut short when the page holds every item", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "First"));
    await openProject(shell);
    await expect.element(row("WEB-1 First")).toBeInTheDocument();
    await expect.element(page.getByText(/Showing the first/)).not.toBeInTheDocument();
  });

  it("shows the loading state while the items load", async () => {
    const shell = installMockCore();
    const release = hold(shell, "core_query:items");
    await openProject(shell);
    await expect
      .element(page.getByRole("status", { name: "Loading items", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No items yet", { exact: true })).not.toBeInTheDocument();
    release();
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items", exact: true }))
      .not.toBeInTheDocument();
  });

  it("creates a task and shows it", async () => {
    const shell = installMockCore();
    await openProject(shell);
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();

    await type("Task title", "Write the docs");
    await page.getByRole("button", { name: "Create task", exact: true }).click();

    await expect
      .element(row("p1-1 Write the docs"))
      .toBeInTheDocument();
    await expect.element(page.getByText("No items yet", { exact: true })).not.toBeInTheDocument();
    expect(shell.calls.find((call) => call.command === "core_execute")?.payload).toEqual({
      command: { type: "create_item", kind: "task", parent: "p1", title: "Write the docs" },
    });
  });

  it("shows the error of a refused task", async () => {
    const shell = installMockCore();
    await openProject(shell);
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: "the document is newer" }),
    );
    await type("Task title", "Nope");
    await page.getByRole("button", { name: "Create task", exact: true }).click();
    await expect
      .element(page.getByText("The task was not created", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("the document is newer", { exact: true }))
      .toBeInTheDocument();
  });

  it("renames an item", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "Old title"));
    await openProject(shell);
    await expect.element(row("WEB-1 Old title")).toBeInTheDocument();

    await page.getByRole("button", { name: "Rename WEB-1", exact: true }).click();
    await type("New title of WEB-1", "New title");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect.element(row("WEB-1 New title")).toBeInTheDocument();
    expect(shell.calls.find((call) => call.payload && JSON.stringify(call.payload).includes("update_item"))?.payload).toEqual({
      command: { type: "update_item", id: "i1", title: "New title" },
    });
  });

  it("shows the error of a refused rename and lets the edit be cancelled", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "Old title"));
    await openProject(shell);
    await expect.element(row("WEB-1 Old title")).toBeInTheDocument();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the title is empty" }),
    );

    await page.getByRole("button", { name: "Rename WEB-1", exact: true }).click();
    await type("New title of WEB-1", " ");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect
      .element(page.getByText("invalid: the title is empty", { exact: true }))
      .toBeInTheDocument();

    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(row("WEB-1 Old title")).toBeInTheDocument();
    await expect
      .element(page.getByText("invalid: the title is empty", { exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows an error, never an empty list, when the items cannot be loaded", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "A task"));
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "validation", message: "invalid: the page limit is out of range" }),
    );
    await openProject(shell);

    await expect
      .element(page.getByText("The items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("invalid: the page limit is out of range", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No items yet", { exact: true })).not.toBeInTheDocument();

    const alert = page.getByRole("alert").filter({ hasText: "The items could not be loaded" });
    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(row("WEB-1 A task")).toBeInTheDocument();
  });
});
