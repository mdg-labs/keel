import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import {
  installMockCore,
  node,
  PERSON,
  person,
  refuse,
  workflow,
  workspaceInfo,
} from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import "@/styles/globals.css";
import { ListView } from "./list-view";

type Shell = ReturnType<typeof installMockCore>;

const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

const REQUIRED_FIELD: FieldDef_Serialize = {
  id: "f1",
  name: "Notes",
  field_type: "text",
  options: [],
  required: true,
  audit,
  tombstone: null,
};

/** A shell with the project `p1`, a workflow, one person and `count` tasks. */
function seed(count = 0): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  for (let index = 1; index <= count; index += 1) {
    shell.state.items.push(node(`i${index}`, "task", `KEEL-${index}`, `Task ${index}`));
  }
  return shell;
}

async function renderList() {
  await renderWithCore(
    <ListView onOpenItem={vi.fn()} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />,
  );
  await expect.element(page.getByRole("textbox", { name: "New task title" })).toBeInTheDocument();
}

function created(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute:create_item")
    .map((call) => (call.payload as { command: unknown }).command);
}

beforeEach(() => {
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

describe("the quick add row", () => {
  it("creates a task under the project from the typed title, clears the input and keeps focus", async () => {
    const shell = seed(1);
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("Write the release notes");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => created(shell)).toEqual([
      { type: "create_item", kind: "task", parent: "p1", title: "Write the release notes" },
    ]);
    await expect.element(input).toHaveValue("");
    await expect.element(input).toHaveFocus();
  });

  it("keeps a title typed while the create is under way, and clears the one that was sent", async () => {
    const shell = seed(1);
    let release = () => {};
    shell.state.gates.set(
      "core_execute:create_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("First");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => created(shell)).toHaveLength(1);
    await input.fill("Second");
    release();

    await expect.element(page.getByRole("button", { name: "Add task", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "First", exact: true })).toBeInTheDocument();
    await expect.element(input).toHaveValue("Second");
    expect(created(shell)).toEqual([
      { type: "create_item", kind: "task", parent: "p1", title: "First" },
    ]);
  });

  it("keeps a title typed while the required fields are read, and hands the one that was sent to the dialog", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    await renderList();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("First");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => shell.callsOf("core_query:list_fields").length).toBeGreaterThan(0);
    await input.fill("Second");
    release();

    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("First");
    expect(document.querySelector<HTMLInputElement>("input[aria-label='New task title']")?.value).toBe(
      "Second",
    );
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("shows the created item in the list after the refetch, and it can be opened", async () => {
    seed(1);
    const onOpenItem = vi.fn();
    await renderWithCore(
      <ListView onOpenItem={onOpenItem} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />,
    );
    await page.getByRole("textbox", { name: "New task title" }).fill("Fresh task");
    await userEvent.keyboard("{Enter}");
    await page.getByRole("button", { name: "Fresh task", exact: true }).click();
    expect(onOpenItem).toHaveBeenCalledWith("i2");
  });

  it("is reachable in a project without items, and keeps its focus when the first item appears", async () => {
    const shell = seed(0);
    await renderList();
    await expect.element(page.getByText("No items yet")).toBeInTheDocument();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("First");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("button", { name: "First", exact: true })).toBeInTheDocument();
    expect(created(shell)).toHaveLength(1);
    await expect.element(input).toHaveFocus();
    await userEvent.keyboard("Second{Enter}");
    await expect.element(page.getByRole("button", { name: "Second", exact: true })).toBeInTheDocument();
    expect(created(shell)).toHaveLength(2);
  });

  it("sends nothing for a blank title", async () => {
    const shell = seed(1);
    await renderList();
    await page.getByRole("textbox", { name: "New task title" }).fill("   ");
    await userEvent.keyboard("{Enter}");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("keeps the typed title and shows the message when the create failed", async () => {
    const shell = seed(1);
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "storage", message: "The workspace could not be written." }),
    );
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("Keep this");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent("The workspace could not be written.");
    await expect.element(input).toHaveValue("Keep this");
    expect(shell.state.items).toHaveLength(1);
    // A second try, with the failure gone, creates it.
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => shell.state.items).toHaveLength(2);
    await expect.element(input).toHaveValue("");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("creates nothing and keeps the title when the required fields could not be read", async () => {
    const shell = seed(1);
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "The fields could not be read." }),
    );
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("Unchecked");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent("The fields could not be read.");
    await expect.element(input).toHaveValue("Unchecked");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("opens the New item dialog with the typed title when the project has required fields", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("Needs notes");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("Needs notes");
    await expect.element(page.getByRole("textbox", { name: "Notes", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute")).toEqual([]);
    // The open dialog hides the row from the accessibility tree, so the input is read directly.
    expect(document.querySelector<HTMLInputElement>("input[aria-label='New task title']")?.value).toBe("");
  });
});

describe("the quick add row in a read-only workspace", () => {
  async function renderReadOnly() {
    const { client } = await renderWithCore(
      <ListView onOpenItem={vi.fn()} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />,
    );
    await expect.element(page.getByRole("textbox", { name: "New task title" })).toBeInTheDocument();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  }

  it("disables the input and the Add task button and sends nothing", async () => {
    const shell = seed(1);
    await renderReadOnly();
    const input = page.getByRole("textbox", { name: "New task title" });
    await expect.element(input).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Add task" })).toBeDisabled();
    (page.getByRole("button", { name: "Add task" }).element() as HTMLElement).click();
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("sends nothing for a title typed before the workspace became read-only", async () => {
    const shell = seed(1);
    const { client } = await renderWithCore(
      <ListView onOpenItem={vi.fn()} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />,
    );
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill("Typed before");
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(input).toBeDisabled();
    (page.getByRole("button", { name: "Add task" }).element() as HTMLElement).click();
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(shell.callsOf("core_query:required_fields")).toEqual([]);
  });

  it("keeps the empty list's state and disables the Add item button it offers", async () => {
    const shell = seed(0);
    await renderReadOnly();
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Add item", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("is enabled in a writable workspace", async () => {
    seed(0);
    await renderList();
    await expect.element(page.getByRole("textbox", { name: "New task title" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Add task" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Add item", exact: true })).toBeEnabled();
  });
});
