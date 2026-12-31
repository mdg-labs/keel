// The calendar popover of the date fields is placed by the stylesheet; without it the popover
// flips between the sides of its trigger while it opens, so a click on a day can miss.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { query } from "@/lib/core";
import { installMatchMedia } from "@/test/match-media";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { Drawer, DrawerPopup, DrawerTitle } from "@/components/ui/drawer";
import { field, node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { installDetailCore } from "./detail-core";
import { customFieldsSlot } from "./fields/fields-section";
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

/** The chip of a property that is a button: its name is the property, and the value when it has one. */
const chip = (property: string) => page.getByRole("button", { name: new RegExp(`^${property}(:|$)`) });

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the item detail panel", () => {
  it("shows the key, kind, title, status, priority, dates, assignees and who changed the item", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(page.getByRole("button", { name: "Copy key KEEL-1" })).toBeInTheDocument();
    await expect.element(page.getByRole("img", { name: "Task", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Medium");
    await expect.element(chip("Start date")).toHaveTextContent("Mar 10, 2026");
    await expect.element(chip("Due date")).toHaveTextContent("Apr 2, 2026");
    await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace" })).toBeInTheDocument();
    await expect.element(page.getByText(/Created by Me on/)).toBeInTheDocument();
    await expect.element(page.getByText(/Updated by Me on/)).toBeInTheDocument();
  });

  it("shows the start and due dates relative to today within a week, with the exact date on hover", async () => {
    vi.useFakeTimers({ now: new Date(2026, 3, 1, 12, 0, 0), toFake: ["Date"] });
    seed();
    await open();
    const start = chip("Start date");
    const due = chip("Due date");
    await expect.element(start).toHaveTextContent("Mar 10, 2026");
    await expect.element(due).toHaveTextContent("Tomorrow");
    const time = due.element().querySelector("time");
    expect(time?.getAttribute("datetime")).toBe("2026-04-02");
    expect(time?.getAttribute("title")).toBe("Apr 2, 2026");
    expect(start.element().querySelector("time")?.getAttribute("title")).toBe("Mar 10, 2026");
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

  it("keeps focus and sends nothing for an Enter that confirms an input method's candidate", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Write better docs");
    title.element().dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true }),
    );
    expect(document.activeElement).toBe(title.element());
    await query({ type: "list_people" });
    expect(core.commandsOf("update_item")).toEqual([]);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", title: "Write better docs" },
    ]);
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

  it("shows the refused title again when nothing was typed since it was sent", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.commandGates.set(
      "update_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    core.state.refuseNext.set("update_item", { kind: "validation", message: "The title is too long." });
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("A refused title");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await expect.element(title).toHaveValue("A refused title");
    core.state.commandGates.delete("update_item");
    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent("The title is too long.");
    await expect.element(title).toHaveValue("A refused title");
  });

  it("keeps a correction typed while the title was being sent when the title is refused", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.commandGates.set(
      "update_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    core.state.refuseNext.set("update_item", { kind: "validation", message: "The title is too long." });
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("A refused title");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await title.fill("The correction");
    core.state.commandGates.delete("update_item");
    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent("The title is too long.");
    await expect.element(title).toHaveValue("The correction");
    expect(core.commandsOf("update_item")).toHaveLength(1);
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
    const status = page.getByRole("combobox", { name: "Status" });
    await expect.element(status).toHaveTextContent("To do");
    await expect.element(status).toHaveAttribute("aria-invalid", "true");
    await expect.element(status).toHaveAccessibleDescription("The workflow does not allow To do to In progress.");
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
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Priority");
  });

  it("sends the start date and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await chip("Start date").click();
    await page.getByRole("button", { name: /March 20th, 2026/ }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", start_date: { type: "set", value: "2026-03-20" } },
    ]);
    await expect.element(chip("Start date")).toHaveTextContent("Mar 20, 2026");
  });

  it("clears the start date with the clear form of the patch", async () => {
    const core = seed();
    await open();
    await chip("Start date").click();
    await page.getByRole("button", { name: "Clear start date" }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", start_date: { type: "clear" } },
    ]);
    await expect.element(chip("Start date")).toHaveTextContent("Start date");
  });

  it("sends the due date and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await chip("Due date").click();
    await page.getByRole("button", { name: /April 15th, 2026/ }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "set", value: "2026-04-15" } },
    ]);
    await expect.element(chip("Due date")).toHaveTextContent("Apr 15, 2026");
  });

  it("clears the due date with the clear form of the patch", async () => {
    const core = seed();
    await open();
    await chip("Due date").click();
    await page.getByRole("button", { name: "Clear due date" }).click();
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "clear" } },
    ]);
    await expect.element(chip("Due date")).toHaveTextContent("Due date");
  });

  it("adds an assignee and shows it after the refetch", async () => {
    const core = seed();
    await open();
    await page.getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    const input = page.getByRole("combobox", { name: "Add assignee" });
    await input.click();
    await expect.element(page.getByRole("option", { name: "Gone Person" })).not.toBeInTheDocument();
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    expect(core.commandsOf("set_assignees")).toEqual([
      { type: "set_assignees", id: "i1", persons: ["u1", "u2"] },
    ]);
    await expect
      .poll(() =>
        [...document.querySelectorAll("[data-slot=avatar-mark]")].map((avatar) =>
          avatar.getAttribute("aria-label"),
        ),
      )
      .toEqual(["Ada Lovelace", "Bob Builder"]);
  });

  it("removes an assignee, also one who was deleted", async () => {
    const core = seed();
    core.state.items[0]!.assignees = ["u1", "u3"];
    await open();
    await page.getByRole("button", { name: "Assignees: Ada Lovelace, deleted person" }).click();
    await expect.element(page.getByText("deleted person", { exact: true })).toBeInTheDocument();
    // The list opens with the editor and hides the chips from assistive technology; closing it brings them back.
    await userEvent.keyboard("{Escape}");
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
    expect(document.querySelector("[data-slot=empty-state] svg")).not.toBeNull();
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

  it("keeps the editors and a title being typed when a refresh of the item fails, and shows the error with a retry", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Half a ti");
    core.state.failNextQuery.set("get_item", { kind: "storage", message: "The disk is gone." });
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(page.getByText("The item could not be refreshed")).toBeInTheDocument();
    await expect.element(page.getByText("The disk is gone.", { exact: true })).toBeInTheDocument();
    await expect.element(title).toHaveValue("Half a ti");
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeInTheDocument();

    core.state.items[0]!.priority = "high";
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("High");
    await expect.element(page.getByText("The item could not be refreshed")).not.toBeInTheDocument();
    await expect.element(title).toHaveValue("Half a ti");
  });

  it("keeps the editors and a title being typed when a refresh of the properties fails, and shows the error with a retry", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Half a ti");
    core.state.failNextQuery.set("list_workflows", { kind: "storage", message: "No workflows." });
    await core.emitChange([{ type: "workflow", id: "w1" }]);
    await expect.element(page.getByText("The item's properties could not be refreshed")).toBeInTheDocument();
    await expect.element(page.getByText("No workflows.", { exact: true })).toBeInTheDocument();
    await expect.element(title).toHaveValue("Half a ti");
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByText("The item's properties could not be refreshed")).not.toBeInTheDocument();
    await expect.element(title).toHaveValue("Half a ti");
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

  it("keeps a title being typed when another process changes the item and the event names no entity", async () => {
    const core = seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("Half a ti");
    core.state.items[0]!.priority = "high";
    core.state.items[0]!.status = DOING;
    const reads = core.queriesOf("get_item").length;
    await core.emitChange();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("High");
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("In progress");
    expect(core.queriesOf("get_item").length).toBeGreaterThan(reads);
    await expect.element(title).toHaveValue("Half a ti");
    expect(core.commandsOf("update_item")).toEqual([]);
    // What was typed is still the draft: confirming it sends it.
    await userEvent.click(title);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => core.commandsOf("update_item")).toHaveLength(1);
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

  it("gives its tabs the metrics of a compact control: 28 px high, in UI size", async () => {
    seed();
    await renderWithCore(
      <ItemDetailPanel itemId="i1" onClose={() => {}} slots={{ history: <p>The history goes here.</p> }} />,
    );
    for (const name of ["Details", "History"]) {
      const tab = page.getByRole("tab", { name }).element();
      await expect.poll(() => tab.getBoundingClientRect().height).toBe(28);
      expect(getComputedStyle(tab).fontSize).toBe("13px");
    }
  });

  it("shows the Details tab again for a fix of a marker alert that works on a field there", async () => {
    const core = seed();
    core.state.fields.push({ ...field("f1", "Estimate", "text"), required: true });
    core.state.projects[0]!.enabled_fields = ["f1"];
    await renderWithCore(
      <ItemDetailPanel
        itemId="i1"
        onClose={() => {}}
        slots={{
          customFields: customFieldsSlot({ onOpenProjectSettings: () => {} }),
          history: <p>The history goes here.</p>,
        }}
      />,
    );
    await expect.element(page.getByRole("textbox", { name: "Estimate", exact: true })).toBeInTheDocument();
    await page.getByRole("tab", { name: "History" }).click();
    await expect.element(page.getByText("The history goes here.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Fill in Estimate" }).click();
    await expect.element(page.getByRole("tab", { name: "Details", selected: true })).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Estimate", exact: true })).toHaveFocus();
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
    await expect.element(chip("Start date")).toBeDisabled();
    await expect.element(chip("Due date")).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace" })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("Medium");
    await expect.element(chip("Start date")).toHaveTextContent("Mar 10, 2026");
    await expect.element(chip("Due date")).toHaveTextContent("Apr 2, 2026");
    await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace" })).toBeInTheDocument();
    expect(core.calls.filter((call) => call.command === "core_execute")).toEqual([]);
  });

  it("keeps them enabled in a writable workspace", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toBeEnabled();
    await expect.element(chip("Start date")).toBeEnabled();
    await expect.element(chip("Due date")).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace" })).toBeEnabled();
  });
});

const rect = (element: Element) => element.getBoundingClientRect();
const popup = () => document.querySelector("[data-slot=drawer-popup]") as HTMLElement;
const properties = () => document.querySelector("[data-slot=item-detail-properties]") as HTMLElement;
const titleField = () => document.querySelector("[aria-label=Title]") as HTMLInputElement;
const chips = () => [...properties().querySelectorAll<HTMLElement>("[role=group] > button")];

/** The colour a class of the theme gives text. */
function colour(className: string): string {
  const probe = document.createElement("span");
  probe.className = className;
  document.body.append(probe);
  const value = getComputedStyle(probe).color;
  probe.remove();
  return value;
}

describe("the panel's frame", () => {
  afterEach(async () => {
    await page.viewport(414, 896);
  });

  it("is 720 px wide, and the whole window when the window is narrower", async () => {
    seed();
    await page.viewport(1280, 800);
    await open();
    await expect.poll(() => rect(popup()).width).toBe(720);
    await page.viewport(600, 800);
    await expect.poll(() => rect(popup()).width).toBe(600);
  });

  it("is one column at every window width, with no properties rail", async () => {
    seed();
    await renderWithCore(
      <ItemDetailPanel itemId="i1" onClose={() => {}} slots={{ description: <p>The description.</p> }} />,
    );
    await expect.element(page.getByRole("group", { name: "Properties" })).toBeVisible();
    expect(document.querySelector("aside")).toBeNull();
    const description = page.getByText("The description.").element();
    for (const width of [600, 1024, 1280, 1920]) {
      await page.viewport(width, 768);
      // The popup's own hairline takes 1 px of the panel.
      await expect.poll(() => rect(popup()).width).toBe(Math.min(width, 720));
      await expect.poll(() => rect(properties()).width).toBeGreaterThanOrEqual(rect(popup()).width - 34);
      expect(rect(properties()).left).toBe(rect(description).left);
      expect(rect(properties()).top).toBeGreaterThanOrEqual(rect(titleField()).bottom);
      expect(rect(description).top).toBeGreaterThanOrEqual(rect(properties()).bottom);
    }
  });

  it("orders the sections: description, sub-items, dependencies, attachments, fields", async () => {
    seed();
    await renderWithCore(
      <ItemDetailPanel
        itemId="i1"
        onClose={() => {}}
        slots={{
          attachments: <p>Files.</p>,
          customFields: <p>Custom rows.</p>,
          dependencies: <p>Links.</p>,
          description: <p>Words.</p>,
          hierarchy: <p>Below.</p>,
          history: <p>Past.</p>,
        }}
      />,
    );
    await expect.element(page.getByText("Words.", { exact: true })).toBeInTheDocument();
    expect(
      [...document.querySelectorAll("section[data-slot^=item-detail-]")].map((section) =>
        section.getAttribute("data-slot"),
      ),
    ).toEqual([
      "item-detail-description",
      "item-detail-hierarchy",
      "item-detail-dependencies",
      "item-detail-attachments",
      "item-detail-customFields",
    ]);
  });

  it("puts the custom rows and then who changed the item under a \"Fields\" header", async () => {
    seed();
    await page.viewport(1280, 800);
    await renderWithCore(
      <ItemDetailPanel itemId="i1" onClose={() => {}} slots={{ customFields: <p>Custom rows.</p> }} />,
    );
    const heading = page.getByRole("heading", { name: "Fields" });
    await expect.element(heading).toBeVisible();
    const section = document.querySelector("[data-slot=item-detail-customFields]") as HTMLElement;
    expect(section.textContent).toMatch(/^FieldsCustom rows\.Created by Me on .*Updated by Me on /);
    // Where there is room, who created and who updated the item are one line.
    const [created, updated] = [...section.querySelectorAll("[data-slot=item-detail-stamps] p")];
    expect(rect(updated!).top).toBe(rect(created!).top);
  });

  it("dims the view behind it without blurring it, and leaves other drawers their blur", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeVisible();
    const backdrop = () => getComputedStyle(document.querySelector("[data-slot=drawer-backdrop]")!);
    expect(backdrop().backdropFilter).toBe("none");
    expect(backdrop().backgroundColor).toMatch(/(\/ 0\.32\)|, 0\.32\))$/);
    await cleanup();
    await renderWithCore(
      <Drawer open position="right">
        <DrawerPopup>
          <DrawerTitle>Another drawer</DrawerTitle>
        </DrawerPopup>
      </Drawer>,
    );
    await expect.element(page.getByText("Another drawer", { exact: true })).toBeInTheDocument();
    expect(backdrop().backdropFilter).toContain("blur(");
  });

  it("has a 44 px header bar with the path, the key, the kind and the actions", async () => {
    const core = seed();
    core.state.items.push(node("e1", "epic", "KEEL-9", "Docs epic"));
    core.state.parents.set("i1", "e1");
    await open();
    const bar = () => document.querySelector("[data-slot=item-panel-bar]") as HTMLElement;
    await expect.poll(() => rect(bar()).height).toBe(44);
    await expect
      .poll(() => [...bar().querySelectorAll("nav li")].map((crumb) => crumb.textContent))
      .toEqual(["Keel", "Docs epic"]);
    await expect.element(page.getByRole("navigation", { name: "Item path" })).toBeVisible();
    await expect.element(page.getByRole("img", { name: "Task", exact: true })).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Item actions" })).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Close" })).toBeVisible();
    expect(bar().textContent).not.toContain("Task");
  });

  it("names the icon buttons of the header bar in a tooltip", async () => {
    seed();
    await open();
    await page.getByRole("button", { name: "Item actions" }).hover();
    await expect.element(page.getByText("Item actions", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Close" }).hover();
    await expect.element(page.getByText("Esc", { exact: true })).toBeVisible();
  });

  it("shows the title in Item title size with a border only on focus", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeVisible();
    const box = () => titleField().closest("[data-slot=input-control]") as HTMLElement;
    const style = getComputedStyle(titleField());
    expect(style.fontSize).toBe("20px");
    expect(style.lineHeight).toBe("28px");
    expect(style.fontWeight).toBe("600");
    expect(getComputedStyle(box()).borderTopColor).toBe("rgba(0, 0, 0, 0)");
    await page.getByRole("textbox", { name: "Title" }).click();
    expect(getComputedStyle(box()).borderTopColor).not.toBe("rgba(0, 0, 0, 0)");
  });

  it("puts the chips for status, priority, assignees and both dates in one row under the title", async () => {
    seed();
    await page.viewport(1280, 800);
    await open();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeVisible();
    expect(chips().map((button) => button.getAttribute("aria-label"))).toEqual([
      "Status",
      "Priority",
      "Assignees: Ada Lovelace",
      "Start date: Mar 10, 2026",
      "Due date: Apr 2, 2026",
    ]);
    for (const button of chips()) {
      expect(rect(button).height).toBe(22);
      expect(rect(button).top).toBe(rect(chips()[0]!).top);
    }
    expect(rect(properties()).top).toBeGreaterThanOrEqual(rect(titleField()).bottom);
  });

  it("reads an unset chip as its name in muted text", async () => {
    const core = seed();
    const item = core.state.items[0]!;
    item.priority = null;
    item.start_date = null;
    item.due_date = null;
    item.assignees = [];
    await open();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toBeVisible();
    expect(chips().map((button) => button.textContent)).toEqual([
      "To do",
      "Priority",
      "Assignees",
      "Start date",
      "Due date",
    ]);
    expect(chips().map((button) => button.getAttribute("aria-label"))).toEqual([
      "Status",
      "Priority",
      "Assignees",
      "Start date",
      "Due date",
    ]);
    for (const button of chips().slice(1)) {
      const name = [...button.querySelectorAll("span")].find((span) => span.textContent === button.textContent)!;
      expect(getComputedStyle(name).color).toBe(colour("text-muted-foreground"));
    }
    expect(properties().querySelector("[data-slot=avatar-empty]")).not.toBeNull();
  });

  it("shows the status and the priority as a mark and a name, and the assignees as avatars and a name", async () => {
    const core = seed();
    await open();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    expect(document.querySelector("[aria-label=Status] [data-slot=status-mark]")).not.toBeNull();
    expect(document.querySelector("[aria-label=Priority] [data-slot=priority-mark]")).not.toBeNull();
    // The marks beside a name are decorative, so the name is read once.
    expect(document.querySelector("[aria-label=Status] [data-slot=status-mark]")?.closest("[aria-hidden=true]")).not.toBeNull();
    const avatar = document.querySelector("[data-slot=avatar-mark]") as HTMLElement;
    expect(rect(avatar).width).toBe(20);
    expect(chip("Assignees").element().textContent).toContain("Ada Lovelace");
    core.state.items[0]!.assignees = ["u1", "u2"];
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.poll(() => chip("Assignees").element().textContent).toContain("2 people");
  });

  it("shows an overdue due date in the overdue colour, and a done item's due date in the normal one", async () => {
    const core = seed();
    const dueColour = () => getComputedStyle(chip("Due date").element().querySelector("time")!).color;
    await open();
    await expect.element(chip("Due date")).toHaveTextContent("Apr 2, 2026");
    expect(dueColour()).toBe(colour("text-overdue"));
    expect(dueColour()).not.toBe(colour("text-chip-foreground"));
    core.state.items[0]!.status = DONE;
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.poll(dueColour).toBe(colour("text-chip-foreground"));
  });

  it("reaches every chip by Tab, in the order of the row, with a focus ring", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("combobox", { name: "Status" })).toBeVisible();
    const [first, ...others] = chips();
    for (let tabs = 0; tabs < 30 && document.activeElement !== first; tabs += 1) {
      await userEvent.keyboard("{Tab}");
    }
    expect(document.activeElement).toBe(first);
    expect(getComputedStyle(first!).boxShadow).not.toBe("none");
    for (const next of others) {
      await userEvent.keyboard("{Tab}");
      expect(document.activeElement).toBe(next);
      expect(getComputedStyle(next).boxShadow).not.toBe("none");
    }
  });

  it("opens each chip's editor from the keyboard and gives the focus back to the chip after an edit", async () => {
    const core = seed();
    await open();
    const status = page.getByRole("combobox", { name: "Status" });
    await expect.element(status).toBeVisible();

    (status.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect.element(status).toHaveTextContent("In progress");
    await expect.element(status).toHaveFocus();

    const priority = page.getByRole("combobox", { name: "Priority" });
    (priority.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("option", { name: "No priority", exact: true }).click();
    await expect.element(priority).toHaveTextContent("Priority");
    await expect.element(priority).toHaveFocus();

    (chip("Assignees").element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect.poll(() => chip("Assignees").element().textContent).toContain("2 people");
    await expect.element(chip("Assignees")).toHaveFocus();

    for (const property of ["Start date", "Due date"]) {
      (chip(property).element() as HTMLElement).focus();
      await userEvent.keyboard("{Enter}");
      await page.getByRole("button", { name: `Clear ${property.toLowerCase()}` }).click();
      await expect.element(chip(property)).toHaveTextContent(property);
      await expect.element(chip(property)).toHaveFocus();
    }
    expect(core.calls.filter((call) => call.command === "core_execute")).toHaveLength(5);
  });

  it("shows the bar with close, and a skeleton in the shape of the title, the chips and the description, while the item loads", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.gates.set("get_item", new Promise<void>((resolve) => (release = resolve)));
    await open();
    const loading = page.getByRole("status", { name: "Loading item" });
    await expect.element(loading).toBeInTheDocument();
    expect(loading.element().querySelectorAll("[data-slot=skeleton]")).toHaveLength(1 + 5 + 2);
    await expect.element(page.getByRole("button", { name: "Close" })).toBeVisible();
    release();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeVisible();
  });

  it("closes from the bar of a state that is not an item", async () => {
    seed();
    const onClose = await open("gone");
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
  });
});

describe("the title in a read-only workspace", () => {
  it("is read-only, keeps its value selectable and sends nothing on Enter or blur", async () => {
    const core = seed();
    await open("i1", { readOnly: true });
    const title = page.getByRole("textbox", { name: "Title" });
    await expect.element(title).toHaveAttribute("readonly");
    await expect.element(title).toHaveValue("Write the docs");
    await title.click();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("button", { name: "Copy key KEEL-1" }).click();
    expect(core.commandsOf("update_item")).toEqual([]);
  });

  it("sends a title typed before the workspace became read-only on neither Enter nor blur", async () => {
    const core = seed();
    const { client } = await renderWithCore(<ItemDetailPanel itemId="i1" onClose={() => {}} />);
    const title = page.getByRole("textbox", { name: "Title" });
    await expect.element(title).toHaveValue("Write the docs");
    await title.fill("Typed before");
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(title).toHaveAttribute("readonly");
    await userEvent.keyboard("{Enter}");
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(core.commandsOf("update_item")).toEqual([]);
  });

  it("is editable in a writable workspace", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toHaveAttribute("readonly");
  });
});
