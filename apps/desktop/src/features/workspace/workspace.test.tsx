import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ThemeProvider } from "@/components/theme-provider";
import type {
  CommandError,
  Executed_Serialize,
  KeelError,
  NodeKind,
  Node_Serialize,
  QueryResult_Serialize,
  WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { WorkspaceScreen } from "./workspace-screen";

const PERSON = "018f0000-0000-7000-8000-000000000001";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

function node(id: string, kind: NodeKind, key: string, title: string): Node_Serialize {
  return {
    id,
    kind,
    title,
    key,
    key_aliases: [],
    status: null,
    workflow: null,
    enabled_fields: [],
    next_item_number: null,
    assignees: [],
    start_date: null,
    due_date: null,
    priority: null,
    rank: "80",
    field_values: {},
    attachments: [],
    audit,
    tombstone: null,
  };
}

function info(readOnly = false): WorkspaceInfo_Serialize {
  return {
    workspace: { id: "w1", name: "My workspace", schema_version: 2, audit },
    person: {
      id: PERSON,
      kind: "human",
      display_name: "Me",
      email: null,
      audit,
      tombstone: null,
    },
    read_only: readOnly,
  };
}

type Call = { command: string; payload: unknown };

/** A command or query as the shell reads it: a tag, and the fields its variant requires. */
type Tagged = { type: string } & Record<string, unknown>;

/**
 * Tauri rejects a call whose argument does not deserialize with a plain string. The core's
 * variants require these fields (the others are optional and default).
 */
const REQUIRED: Record<string, string[]> = {
  create_project: ["name", "key_prefix"],
  create_item: ["kind", "parent", "title"],
  update_item: ["id"],
  list_projects: [],
  items: [],
};

function read(argument: unknown, name: "command" | "query"): Tagged {
  const value = (argument as Record<string, unknown>)[name] as Tagged | undefined;
  const required = value && typeof value.type === "string" ? REQUIRED[value.type] : undefined;
  if (!value || !required) {
    throw `invalid args \`${name}\` for command: unknown variant \`${String(value?.type)}\``;
  }
  const missing = required.filter((field) => !(field in value));
  if (missing.length > 0) {
    throw `invalid args \`${name}\` for command: missing field \`${missing[0]}\``;
  }
  return value;
}

function executed(...changed: Executed_Serialize["changed"]): Executed_Serialize {
  return {
    command_id: "c1",
    change: changed.length > 0 ? { peer: "1", counter: 1 } : null,
    version: "01",
    created: changed,
    changed,
    inverse: null,
  };
}

/** An in-memory stand-in for the shell's commands that records what the screen sent. */
function fakeShell(options: { readOnly?: boolean } = {}) {
  const calls: Call[] = [];
  const state = {
    projects: [] as Node_Serialize[],
    items: [] as Node_Serialize[],
    /** The match count the `items` answers report instead of the number of rows. */
    itemsTotal: null as number | null,
    /**
     * What the next call answers instead, once, by command name; `core_query` and `core_execute`
     * are told apart by the type of the query or command (`core_query:items`).
     */
    failNext: new Map<string, () => never>(),
    /** A command waits for its gate before it answers; keyed like `failNext`. */
    gates: new Map<string, Promise<void>>(),
    /** The answer of `core_query:items` and `core_query:list_projects` of another kind, once. */
    wrongAnswer: null as QueryResult_Serialize | null,
    /**
     * Starting failed with this error. As in the shell, it answers every `workspace_info` until
     * one asks to retry after the cause is gone (`startupFixed`).
     */
    startupError: null as CommandError | null,
    startupFixed: false,
  };
  mockIPC(
    async (command, payload) => {
      calls.push({ command, payload });
      const tagged =
        command === "core_execute"
          ? read(payload, "command")
          : command === "core_query"
            ? read(payload, "query")
            : null;
      const key = tagged ? `${command}:${tagged.type}` : command;
      await state.gates.get(key);
      const failure = state.failNext.get(key);
      if (failure) {
        state.failNext.delete(key);
        failure();
      }
      switch (key) {
        case "app_info":
          return { name: "Keel", version: "0.0.0" };
        case "workspace_info": {
          const { retry } = payload as { retry: boolean };
          if (state.startupError) {
            if (retry && state.startupFixed) state.startupError = null;
            else throw state.startupError;
          }
          return info(options.readOnly);
        }
        case "core_query:list_projects": {
          if (state.wrongAnswer) {
            const answer = state.wrongAnswer;
            state.wrongAnswer = null;
            return answer;
          }
          return { type: "projects", value: state.projects } satisfies QueryResult_Serialize;
        }
        case "core_execute:create_project": {
          const { name, key_prefix } = tagged as unknown as { name: string; key_prefix: string };
          const id = `p${state.projects.length + 1}`;
          state.projects.push(node(id, "project", key_prefix, name));
          return executed({ type: "project", id });
        }
        case "core_query:items":
          return {
            type: "items",
            value: {
              rows: state.items.map((item) => ({
                node: item,
                shown_status: item.status,
                shown_parent: "p1",
                project: "p1",
              })),
              total: state.itemsTotal ?? state.items.length,
            },
          } satisfies QueryResult_Serialize;
        case "core_execute:create_item": {
          const { title, parent } = tagged as unknown as { title: string; parent: string };
          const id = `i${state.items.length + 1}`;
          state.items.push(node(id, "task", `${parent}-${state.items.length + 1}`, title));
          return executed({ type: "item", id });
        }
        case "core_execute:update_item": {
          const { id, title } = tagged as unknown as { id: string; title?: string };
          const item = state.items.find((candidate) => candidate.id === id);
          if (item && title) item.title = title;
          return executed({ type: "item", id });
        }
        default:
          throw new Error(`unexpected command ${key}`);
      }
    },
    { shouldMockEvents: true },
  );
  return { calls, state };
}

function refuse(error: CommandError | KeelError) {
  return () => {
    // The shell rejects with the serialized error, an object.
    throw error;
  };
}

function renderScreen() {
  return render(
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
    fakeShell();
    renderScreen();
    expect(screen.getByRole("status", { name: "Opening your workspace" })).toBeTruthy();
    expect(await screen.findByRole("heading", { level: 1, name: "My workspace" })).toBeTruthy();
    expect(screen.getByText("Working as Me")).toBeTruthy();
    expect(screen.queryByRole("status", { name: "Opening your workspace" })).toBeNull();
  });

  it("shows the typed error of the workspace and retries starting, which succeeds once the cause is gone", async () => {
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
    shell.state.failNext.set("workspace_info", () => {
      throw new Error("the webview lost the shell");
    });
    renderScreen();
    expect(
      await screen.findByText("The command did not finish: Error: the webview lost the shell"),
    ).toBeTruthy();
  });

  it("says a workspace is read-only and offers no way to change it", async () => {
    fakeShell({ readOnly: true });
    renderScreen();
    expect(await screen.findByText("This workspace is read-only")).toBeTruthy();
    expect(await screen.findByText("No projects yet")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create project" })).toBeNull();
  });
});

describe("the projects", () => {
  it("shows a loading state, then the empty state", async () => {
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
    shell.state.wrongAnswer = { type: "items", value: { rows: [], total: 0 } };
    renderScreen();

    expect(await screen.findByText("The projects could not be loaded")).toBeTruthy();
    expect(screen.getByText("The core answered list_projects with items, not projects")).toBeTruthy();
    expect(screen.queryByText("No projects yet")).toBeNull();
  });

  it("loads the projects again when the core reports a change", async () => {
    const shell = fakeShell();
    renderScreen();
    await screen.findByText("No projects yet");

    shell.state.projects.push(node("p9", "project", "ELSE", "From elsewhere"));
    await act(async () => {
      await emit("core-changed", {
        command_id: "c9",
        entities: [{ type: "project", id: "p9" }],
        version: "0a",
      });
    });
    expect(await screen.findByRole("button", { name: "ELSE From elsewhere" })).toBeTruthy();
  });
});

describe("the items of a project", () => {
  async function openProject(shell: ReturnType<typeof fakeShell>) {
    shell.state.projects.push(node("p1", "project", "WEB", "Website"));
    renderScreen();
    fireEvent.click(await screen.findByRole("button", { name: "WEB Website" }));
    return screen.findByRole("heading", { level: 2, name: "Items of Website" });
  }

  it("asks for the items of the selected project only, with a loading and an empty state", async () => {
    const shell = fakeShell();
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
    const shell = fakeShell();
    shell.state.items.push(node("i1", "task", "WEB-1", "First"), node("i2", "task", "WEB-2", "Second"));
    shell.state.itemsTotal = 1500;
    await openProject(shell);
    expect(await screen.findByText("Showing the first 2 of 1500 items.")).toBeTruthy();
    expect(screen.getByText("WEB-2 Second")).toBeTruthy();
  });

  it("says nothing of a page cut short when the page holds every item", async () => {
    const shell = fakeShell();
    shell.state.items.push(node("i1", "task", "WEB-1", "First"));
    await openProject(shell);
    await screen.findByText("WEB-1 First");
    expect(screen.queryByText(/Showing the first/)).toBeNull();
  });

  it("shows the loading state while the items load", async () => {
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
    const shell = fakeShell();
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
