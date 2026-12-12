import { clearMocks } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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

function type(label: string, value: string) {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
}

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the workspace screen", () => {
  it("shows a loading state until the workspace answers, then the workspace and the person", async () => {
    installMockCore();
    renderScreen();
    expect(screen.getByRole("status", { name: "Opening your workspace" })).toBeTruthy();
    expect(await screen.findByRole("heading", { level: 1, name: "My workspace" })).toBeTruthy();
    expect(screen.getByText("Working as Me")).toBeTruthy();
    expect(screen.queryByRole("status", { name: "Opening your workspace" })).toBeNull();
  });

  it("shows the typed error of the workspace and retries starting, which succeeds once the cause is gone", async () => {
    const shell = installMockCore();
    shell.state.startupError = {
      kind: "startup",
      message: "the workspace is held by another process",
    };
    renderScreen();
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("The workspace could not be opened")).toBeTruthy();
    expect(within(alert).getByText("the workspace is held by another process")).toBeTruthy();
    expect(screen.queryByRole("heading", { level: 1 })).toBeNull();

    // The cause is still there: the retry asks the shell to start again and fails again.
    fireEvent.click(within(alert).getByRole("button", { name: "Try again" }));
    await within(await screen.findByRole("alert")).findByText(
      "the workspace is held by another process",
    );
    expect(screen.queryByRole("heading", { level: 1 })).toBeNull();

    shell.state.startupFixed = true;
    fireEvent.click(within(screen.getByRole("alert")).getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("heading", { level: 1, name: "My workspace" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();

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
    renderScreen();
    expect(
      await screen.findByText(
        "The app could not run the command: command workspace_info not found",
      ),
    ).toBeTruthy();
  });

  it("shows a rejected call, one that is an Error, as an error", async () => {
    const shell = installMockCore();
    shell.state.failNext.set("workspace_info", () => {
      throw new Error("the webview lost the shell");
    });
    renderScreen();
    expect(
      await screen.findByText("The command did not finish: Error: the webview lost the shell"),
    ).toBeTruthy();
  });

  it("says a workspace is read-only and offers no way to change it", async () => {
    installMockCore({ readOnly: true });
    renderScreen();
    expect(await screen.findByText("This workspace is read-only")).toBeTruthy();
    expect(await screen.findByText("No projects yet")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create project" })).toBeNull();
  });
});

describe("the projects", () => {
  it("shows a loading state, then the empty state", async () => {
    const shell = installMockCore();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_projects",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    renderScreen();
    expect(await screen.findByRole("status", { name: "Loading projects" })).toBeTruthy();
    expect(screen.queryByText("No projects yet")).toBeNull();
    release();
    expect(await screen.findByText("No projects yet")).toBeTruthy();
    expect(screen.queryByRole("status", { name: "Loading projects" })).toBeNull();
  });

  it("creates a project and shows it in the list", async () => {
    const shell = installMockCore();
    renderScreen();
    await screen.findByText("No projects yet");

    type("Project name", "Website");
    type("Project key", "WEB");
    fireEvent.click(screen.getByRole("button", { name: "Create project" }));

    const project = await screen.findByRole("button", { name: "WEB Website" });
    expect(project).toBeTruthy();
    expect(screen.queryByText("No projects yet")).toBeNull();
    expect((screen.getByLabelText("Project name") as HTMLInputElement).value).toBe("");
    expect(shell.calls.find((call) => call.command === "core_execute")?.payload).toEqual({
      command: { type: "create_project", name: "Website", key_prefix: "WEB" },
    });
  });

  it("shows the error of a refused project and keeps what was typed", async () => {
    const shell = installMockCore();
    renderScreen();
    await screen.findByText("No projects yet");
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: "invalid: the key prefix WEB is already used" }),
    );

    type("Project name", "Website");
    type("Project key", "WEB");
    fireEvent.click(screen.getByRole("button", { name: "Create project" }));

    expect(await screen.findByText("The project was not created")).toBeTruthy();
    expect(screen.getByText("invalid: the key prefix WEB is already used")).toBeTruthy();
    expect((screen.getByLabelText("Project name") as HTMLInputElement).value).toBe("Website");
    expect(screen.getByText("No projects yet")).toBeTruthy();
  });

  it("shows an error, never an empty list, when the projects cannot be loaded", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "WEB", "Website"));
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "storage: disk" }),
    );
    renderScreen();

    expect(await screen.findByText("The projects could not be loaded")).toBeTruthy();
    expect(screen.getByText("storage: disk")).toBeTruthy();
    expect(screen.queryByText("No projects yet")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("button", { name: "WEB Website" })).toBeTruthy();
  });

  it("shows an error, never an empty list, when the core answers with another kind of result", async () => {
    const shell = installMockCore();
    shell.state.wrongAnswer = { type: "items", value: { rows: [], total: 0 } };
    renderScreen();

    expect(await screen.findByText("The projects could not be loaded")).toBeTruthy();
    expect(screen.getByText("The core answered list_projects with items, not projects")).toBeTruthy();
    expect(screen.queryByText("No projects yet")).toBeNull();
  });

  it("loads the projects again when the core reports a change", async () => {
    const shell = installMockCore();
    renderScreen();
    await screen.findByText("No projects yet");

    shell.state.projects.push(node("p9", "project", "ELSE", "From elsewhere"));
    await shell.emitChange([{ type: "project", id: "p9" }]);
    expect(await screen.findByRole("button", { name: "ELSE From elsewhere" })).toBeTruthy();
  });
});

describe("the items of a project", () => {
  async function openProject(shell: ReturnType<typeof installMockCore>) {
    shell.state.projects.push(node("p1", "project", "WEB", "Website"));
    renderScreen();
    fireEvent.click(await screen.findByRole("button", { name: "WEB Website" }));
    return screen.findByRole("heading", { level: 2, name: "Items of Website" });
  }

  it("asks for the items of the selected project only, with a loading and an empty state", async () => {
    const shell = installMockCore();
    await openProject(shell);
    expect(await screen.findByText("No items yet")).toBeTruthy();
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
    expect(await screen.findByText("Showing the first 2 of 1500 items.")).toBeTruthy();
    expect(screen.getByText("WEB-2 Second")).toBeTruthy();
  });

  it("says nothing of a page cut short when the page holds every item", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "First"));
    await openProject(shell);
    await screen.findByText("WEB-1 First");
    expect(screen.queryByText(/Showing the first/)).toBeNull();
  });

  it("shows the loading state while the items load", async () => {
    const shell = installMockCore();
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await openProject(shell);
    expect(screen.getByRole("status", { name: "Loading items" })).toBeTruthy();
    expect(screen.queryByText("No items yet")).toBeNull();
    release();
    expect(await screen.findByText("No items yet")).toBeTruthy();
    expect(screen.queryByRole("status", { name: "Loading items" })).toBeNull();
  });

  it("creates a task and shows it", async () => {
    const shell = installMockCore();
    await openProject(shell);
    await screen.findByText("No items yet");

    type("Task title", "Write the docs");
    fireEvent.click(screen.getByRole("button", { name: "Create task" }));

    expect(await screen.findByText("p1-1 Write the docs")).toBeTruthy();
    expect(screen.queryByText("No items yet")).toBeNull();
    expect(shell.calls.find((call) => call.command === "core_execute")?.payload).toEqual({
      command: { type: "create_item", kind: "task", parent: "p1", title: "Write the docs" },
    });
  });

  it("shows the error of a refused task", async () => {
    const shell = installMockCore();
    await openProject(shell);
    await screen.findByText("No items yet");
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: "the document is newer" }),
    );
    type("Task title", "Nope");
    fireEvent.click(screen.getByRole("button", { name: "Create task" }));
    expect(await screen.findByText("The task was not created")).toBeTruthy();
    expect(screen.getByText("the document is newer")).toBeTruthy();
  });

  it("renames an item", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "Old title"));
    await openProject(shell);
    await screen.findByText("WEB-1 Old title");

    fireEvent.click(screen.getByRole("button", { name: "Rename WEB-1" }));
    type("New title of WEB-1", "New title");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("WEB-1 New title")).toBeTruthy();
    expect(shell.calls.find((call) => call.payload && JSON.stringify(call.payload).includes("update_item"))?.payload).toEqual({
      command: { type: "update_item", id: "i1", title: "New title" },
    });
  });

  it("shows the error of a refused rename and lets the edit be cancelled", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "Old title"));
    await openProject(shell);
    await screen.findByText("WEB-1 Old title");
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the title is empty" }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Rename WEB-1" }));
    type("New title of WEB-1", " ");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("invalid: the title is empty")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.getByText("WEB-1 Old title")).toBeTruthy();
    expect(screen.queryByText("invalid: the title is empty")).toBeNull();
  });

  it("shows an error, never an empty list, when the items cannot be loaded", async () => {
    const shell = installMockCore();
    shell.state.items.push(node("i1", "task", "WEB-1", "A task"));
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "validation", message: "invalid: the page limit is out of range" }),
    );
    await openProject(shell);

    expect(await screen.findByText("The items could not be loaded")).toBeTruthy();
    expect(screen.getByText("invalid: the page limit is out of range")).toBeTruthy();
    expect(screen.queryByText("No items yet")).toBeNull();

    const alert = screen.getByText("The items could not be loaded").closest("[role=alert]");
    fireEvent.click(within(alert as HTMLElement).getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("WEB-1 A task")).toBeTruthy();
  });
});
