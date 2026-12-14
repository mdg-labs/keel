// The calendar popover of the date fields is placed by the stylesheet; without it the popover
// flips between the sides of its trigger while it opens, so a click on a day can miss.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { installDetailCore } from "./detail-core";
import { ItemDetailPanel } from "./panel";

type Core = ReturnType<typeof installDetailCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** A core with the project `p1`, a workflow whose allow-list leaves To do -> Done out, three people and the task `i1`. */
function seed(): Core {
  const core = installDetailCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  core.state.projects.push(project);
  const flow = workflow("w1", [
    { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
    { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    { id: DONE, name: "Done", category: "done", color: "#22c55e" },
  ]);
  flow.transitions = [
    [TODO, DOING],
    [DOING, TODO],
    [DOING, DONE],
  ];
  core.state.workflows.push(flow);
  core.state.people.push(
    person(PERSON, "Me"),
    person("u1", "Ada Lovelace"),
    person("u2", "Bob Builder"),
    person("u3", "Gone Person", true),
  );
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = TODO;
  item.priority = "medium";
  item.start_date = "2026-03-10";
  item.due_date = "2026-04-02";
  item.assignees = ["u1"];
  core.state.items.push(item);
  return core;
}

/** Opens the panel; `readOnly` has it know the workspace is read-only, as the shell does once it has opened it. */
async function open(itemId = "i1", options: { readOnly?: boolean } = {}) {
  const onClose = vi.fn();
  const { client } = await renderWithCore(<ItemDetailPanel itemId={itemId} onClose={onClose} />);
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  return onClose;
}

async function chooseOption(trigger: string, option: string) {
  await page.getByRole("combobox", { name: trigger, exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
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

describe("the item detail panel", () => {
  it("shows the key, kind, title, status, priority, dates, assignees and who changed the item", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(page.getByRole("button", { name: "Copy key KEEL-1" })).toBeInTheDocument();
    await expect.element(page.getByText("Task", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Medium");
    await expect.element(page.getByRole("button", { name: "Start date" })).toHaveTextContent("Mar 10, 2026");
    await expect.element(page.getByRole("button", { name: "Due date" })).toHaveTextContent("Apr 2, 2026");
    await expect.element(page.getByText("Ada Lovelace", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(/Created by Me on/)).toBeInTheDocument();
    await expect.element(page.getByText(/Updated by Me on/)).toBeInTheDocument();
  });

  it("copies the key", async () => {
    seed();
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    await open();
    await page.getByRole("button", { name: "Copy key KEEL-1" }).click();
    expect(writeText).toHaveBeenCalledWith("KEEL-1");
    await expect.element(page.getByText("Copied", { exact: true })).toBeInTheDocument();
  });

  it("says when the key could not be copied", async () => {
    seed();
    const writeText = vi.fn().mockRejectedValue(new Error("denied"));
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    await open();
    await page.getByRole("button", { name: "Copy key KEEL-1" }).click();
    await expect.element(page.getByText("Could not copy", { exact: true })).toBeInTheDocument();
  });

  it("sends the new title and shows it after the refetch", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Write better docs");
    await userEvent.keyboard("{Enter}");
    await expect.element(title).toHaveValue("Write better docs");
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", title: "Write better docs" },
    ]);
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    expect(core.state.items[0]?.title).toBe("Write better docs");
  });

  it("sends nothing for a title that was not changed", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.click();
    await userEvent.keyboard("{Enter}");
    expect(core.commandsOf("update_item")).toEqual([]);
  });

  it("shows the core's message for a title it refuses and keeps what was typed", async () => {
    const core = seed();
    core.state.refuseNext.set("update_item", { kind: "validation", message: "The title is empty." });
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("   ");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent("The title is empty.");
    await expect.element(title).toHaveValue("");
  });

  it("sends the status and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await chooseOption("Status", "In progress");
    expect(core.commandsOf("set_status")).toEqual([{ type: "set_status", id: "i1", status: DOING }]);
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("In progress");
  });

  it("disables a status the allow-list forbids from the current one", async () => {
    const core = seed();
    await open();
    await page.getByRole("combobox", { name: "Status", exact: true }).click();
    await expect
      .element(page.getByRole("option", { name: "Done", exact: true }))
      .toHaveAttribute("aria-disabled", "true");
    await expect
      .element(page.getByRole("option", { name: "In progress", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    expect(core.commandsOf("set_status")).toEqual([]);
  });

  it("shows the core's message and the old status when it refuses a transition", async () => {
    const core = seed();
    core.state.refuseNext.set("set_status", {
      kind: "validation",
      message: "The workflow does not allow To do to In progress.",
    });
    await open();
    await chooseOption("Status", "In progress");
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("The workflow does not allow To do to In progress.");
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
  });

  it("sends the priority and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await chooseOption("Priority", "Urgent");
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "set", value: "urgent" } },
    ]);
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Urgent");
  });

  it("clears the priority with the clear form of the patch", async () => {
    const core = seed();
    await open();
    await chooseOption("Priority", "No priority");
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "clear" } },
    ]);
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("No priority");
  });

  it("sends the start date and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await page.getByRole("button", { name: "Start date" }).click();
    await page.getByRole("button", { name: /March 20th, 2026/ }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", start_date: { type: "set", value: "2026-03-20" } },
    ]);
    await expect.element(page.getByRole("button", { name: "Start date" })).toHaveTextContent("Mar 20, 2026");
  });

  it("clears the start date with the clear form of the patch", async () => {
    const core = seed();
    await open();
    await page.getByRole("button", { name: "Start date" }).click();
    await page.getByRole("button", { name: "Clear start date" }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", start_date: { type: "clear" } },
    ]);
    await expect.element(page.getByRole("button", { name: "Start date" })).toHaveTextContent("No date");
  });

  it("sends the due date and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await page.getByRole("button", { name: "Due date" }).click();
    await page.getByRole("button", { name: /April 15th, 2026/ }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "set", value: "2026-04-15" } },
    ]);
    await expect.element(page.getByRole("button", { name: "Due date" })).toHaveTextContent("Apr 15, 2026");
  });

  it("clears the due date with the clear form of the patch", async () => {
    const core = seed();
    await open();
    await page.getByRole("button", { name: "Due date" }).click();
    await page.getByRole("button", { name: "Clear due date" }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "clear" } },
    ]);
    await expect.element(page.getByRole("button", { name: "Due date" })).toHaveTextContent("No date");
  });

  it("adds an assignee and shows it after the refetch", async () => {
    const core = seed();
    await open();
    const input = page.getByRole("combobox", { name: "Add assignee" });
    await input.click();
    await expect.element(page.getByRole("option", { name: "Gone Person" })).not.toBeInTheDocument();
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    expect(core.commandsOf("set_assignees")).toEqual([
      { type: "set_assignees", id: "i1", persons: ["u1", "u2"] },
    ]);
    await expect
      .poll(() =>
        [...document.querySelectorAll("[data-slot=combobox-chip]")].map((chip) => chip.textContent),
      )
      .toEqual(["Ada Lovelace", "Bob Builder"]);
  });

  it("removes an assignee, also one who was deleted", async () => {
    const core = seed();
    core.state.items[0]!.assignees = ["u1", "u3"];
    await open();
    await expect.element(page.getByText("deleted person", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Remove deleted person" }).click();
    expect(core.commandsOf("set_assignees")).toEqual([
      { type: "set_assignees", id: "i1", persons: ["u1"] },
    ]);
  });

  it("shows a skeleton while the item loads", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.gates.set("get_item", new Promise<void>((resolve) => (release = resolve)));
    await open();
    await expect.element(page.getByRole("status", { name: "Loading item" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });

  it("says so when the item no longer exists or is deleted", async () => {
    seed();
    await open("gone");
    await expect
      .element(page.getByText("This item no longer exists or is deleted.", { exact: true }))
      .toBeInTheDocument();
  });

  it("shows the error of a failed read and loads the item on retry", async () => {
    const core = seed();
    core.state.failNextQuery.set("get_item", { kind: "storage", message: "The disk is gone." });
    await open();
    await expect.element(page.getByText("The disk is gone.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });

  it("shows the error of a failed read of the properties and retries it", async () => {
    const core = seed();
    core.state.failNextQuery.set("list_workflows", { kind: "storage", message: "No workflows." });
    await open();
    await expect.element(page.getByText("No workflows.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
  });

  it("refreshes an item changed elsewhere without losing a title being typed", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Half a ti");
    core.state.items[0]!.priority = "high";
    core.state.items[0]!.status = DOING;
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("High");
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("In progress");
    await expect.element(title).toHaveValue("Half a ti");
    expect(core.commandsOf("update_item")).toEqual([]);
  });

  it("shows the title another writer changed when none is being typed", async () => {
    const core = seed();
    await open();
    core.state.items[0]!.title = "Renamed elsewhere";
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Renamed elsewhere");
  });

  it("closes on Esc, and Esc in an edited title only reverts the edit", async () => {
    seed();
    const onClose = await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Typing");
    await userEvent.keyboard("{Escape}");
    await expect.element(title).toHaveValue("Write the docs");
    expect(onClose).not.toHaveBeenCalled();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
  });

  it("shows what later items fill into its sections, the history in a tab of its own", async () => {
    seed();
    await renderWithCore(
      <ItemDetailPanel
        itemId="i1"
        onClose={() => {}}
        slots={{ history: <p>The history goes here.</p>, hierarchy: <p>The tree goes here.</p> }}
      />,
    );
    await expect.element(page.getByText("The tree goes here.", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("The history goes here.", { exact: true })).not.toBeInTheDocument();
    await page.getByRole("tab", { name: "History" }).click();
    await expect.element(page.getByText("The history goes here.", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("The tree goes here.", { exact: true })).not.toBeInTheDocument();
  });

  it("gives a section that is a function of the item the item it is shown for", async () => {
    seed();
    await renderWithCore(
      <ItemDetailPanel
        itemId="i1"
        onClose={() => {}}
        slots={{ hierarchy: (detail) => <p>Under {detail.parent}.</p> }}
      />,
    );
    await expect.element(page.getByText("Under p1.", { exact: true })).toBeInTheDocument();
  });
});

describe("the properties in a read-only workspace", () => {
  it("disables status, priority, both dates and assignees and keeps their values readable", async () => {
    const core = seed();
    await open("i1", { readOnly: true });
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Start date" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Due date" })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Add assignee" })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Medium");
    await expect.element(page.getByRole("button", { name: "Start date" })).toHaveTextContent("Mar 10, 2026");
    await expect.element(page.getByRole("button", { name: "Due date" })).toHaveTextContent("Apr 2, 2026");
    await expect.element(page.getByText("Ada Lovelace", { exact: true })).toBeInTheDocument();
    expect(core.calls.filter((call) => call.command === "core_execute")).toEqual([]);
  });

  it("keeps them enabled in a writable workspace", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Start date" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Due date" })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Add assignee" })).toBeEnabled();
  });
});
