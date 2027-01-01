// The timeline line and the icons are laid out by the stylesheet.
import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import type { HistoryEntry_Serialize } from "@/lib/bindings.gen";
import { PERSON } from "@/test/mock-core";
import { formatLocalDate, formatTimestamp } from "./format-time";
import { HistoryEntryView } from "./entry";
import {
  ADA,
  change,
  DOING,
  entry,
  GONE,
  LEGACY,
  namesIn,
  readyNames,
  sized,
  SYSTEM,
  TODO,
} from "./test-fixtures";
import type { HistoryNames } from "./use-history-names";

afterEach(cleanup);

async function show(item: HistoryEntry_Serialize, names: HistoryNames = readyNames()) {
  await render(
    <ol>
      <HistoryEntryView entry={item} names={names} />
    </ol>,
  );
}

const text = (value: string) => page.getByText(value, { exact: true });

/** Everything the entries say happened, a string for each line. */
const lines = () =>
  [...document.querySelectorAll("[data-slot=history-entry] > div > p, [data-slot=history-entry] ul > li")].map(
    (line) => line.textContent,
  );

async function says(item: HistoryEntry_Serialize, expected: string[]) {
  await show(item);
  await expect.poll(lines).toEqual(expected);
  await cleanup();
}

/** The icons of the entries on screen, by their Lucide names. */
const icons = () =>
  [...document.querySelectorAll("[data-slot=history-entry] > div:first-child > svg")].map(
    (icon) => icon.getAttribute("class")?.match(/lucide-([\w-]+)/)?.[1],
  );

async function drawn(items: HistoryEntry_Serialize[]) {
  await render(
    <ol>
      {items.map((item) => (
        <HistoryEntryView entry={item} key={item.command_id} names={readyNames()} />
      ))}
    </ol>,
  );
}

describe("a history entry", () => {
  it("shows who, what changed and when, with the time relative", async () => {
    const item = entry("set_status", [change("status_id", TODO, DOING)], {
      author: ADA,
      ts: Date.now() - 2 * 3_600_000 - 60_000,
    });
    await show(item);
    await expect.element(text("Ada Lovelace")).toBeInTheDocument();
    await expect.element(text("Status: To do → In progress")).toBeInTheDocument();
    await expect.element(text("2 h ago")).toBeInTheDocument();
    expect(document.querySelector("time")?.getAttribute("datetime")).toBe(
      new Date(item.ts).toISOString(),
    );
  });

  it("shows the exact time and the client in a tooltip on the time", async () => {
    const item = entry("set_status", [change("status_id", TODO, DOING)], {
      ts: Date.now() - 2 * 3_600_000,
      client: "mcp",
    });
    await show(item);
    await text("2 h ago").hover();
    await expect.element(text(`${formatTimestamp(item.ts)} · via mcp`)).toBeVisible();
  });

  it("gives the exact time and the client to a screen reader, with no tab stop in the entry", async () => {
    const item = entry("set_status", [change("status_id", TODO, DOING)], {
      ts: Date.now() - 2 * 3_600_000,
      client: "mcp",
    });
    await show(item);
    const hidden = text(`${formatTimestamp(item.ts)}, written by the mcp client`);
    await expect.element(hidden).toBeInTheDocument();
    const box = hidden.element().getBoundingClientRect();
    expect(box.width).toBeLessThanOrEqual(1);
    expect(box.height).toBeLessThanOrEqual(1);
    expect(
      document.querySelectorAll("[data-slot=history-entry] :is(a, button, input, [tabindex]):not([tabindex='-1'])"),
    ).toHaveLength(0);
  });

  it("refreshes the relative time while it is shown and stops when it is gone", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    try {
      const item = entry("update_item", [change("title", "A", "B")], { ts: Date.now() });
      await show(item);
      await expect.element(text("just now")).toBeInTheDocument();
      expect(vi.getTimerCount()).toBe(1);
      await vi.advanceTimersByTimeAsync(2 * 60_000);
      await expect.element(text("2 min ago")).toBeInTheDocument();
      await cleanup();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("marks an agent's entry with one outline badge and a human's with none", async () => {
    await show(entry("update_item", [], { author: ADA, author_kind: "agent", client: "mcp" }));
    await expect.element(text("agent")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=badge]")).toHaveLength(1);
    await cleanup();
    await show(entry("update_item", [change("title", "A", "B")]));
    await expect.element(text("Title: A → B")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=badge]")).toHaveLength(0);
  });

  it("draws an icon per kind of change, and the hairline only between entries", async () => {
    await drawn([
      entry("create_item", [change("title", null, "Draft")]),
      entry("update_item", [change("title", "A", "B")]),
      entry("move_item", [change("parent", "e1", "e2")]),
      entry("set_status", [change("status_id", TODO, DOING)]),
      entry("set_assignees", [change(`assignee_ids.${ADA}`, null, true)]),
      entry("add_attachment", [sized("attachments", { added: 1, removed: 0 })]),
      entry("add_dependency", [change("from", null, "i1")], { entity: { type: "dependency", id: "d1" } }),
      entry("delete_item", [change("deleted", false, true)]),
      entry("restore_item", [change("deleted", true, false)]),
    ]);
    expect(icons()).toEqual([
      "plus",
      "pencil",
      "move",
      "circle-dot",
      "users",
      "paperclip",
      "waypoints",
      "trash",
      "undo-2",
    ]);
    for (const icon of document.querySelectorAll("[data-slot=history-entry] svg")) {
      expect(icon.getAttribute("aria-hidden")).toBe("true");
      expect(icon.getBoundingClientRect().width).toBe(14);
    }
    const hairlines = [...document.querySelectorAll<HTMLElement>("[data-slot=history-line]")];
    expect(hairlines.map((line) => getComputedStyle(line).display !== "none")).toEqual([
      true,
      true,
      true,
      true,
      true,
      true,
      true,
      true,
      false,
    ]);
  });

  it("tells the kind of a batch from what it changed", async () => {
    await drawn([
      entry("batch", [change("kind", null, "task"), change("title", null, "Draft"), change("status_id", null, TODO)]),
      entry("batch", [change("status_id", TODO, DOING), change("rank", "80", "7f")]),
      entry("batch", [change(`assignee_ids.${ADA}`, null, true)]),
      entry("batch", [change("parent", "e1", "e2")]),
      entry("batch", [sized("attachments", { added: 2, removed: 0 })]),
      entry("batch", [change("from", null, "i1")], { entity: { type: "dependency", id: "d1" } }),
      entry("batch", [change("deleted_with", null, "e1")]),
      entry("batch", [change("deleted_with", "e1", null)]),
      entry("batch", [change("deleted", true, false)]),
      entry("batch", [change("title", "A", "B")]),
    ]);
    expect(icons()).toEqual([
      "plus",
      "circle-dot",
      "users",
      "move",
      "paperclip",
      "waypoints",
      "trash",
      "undo-2",
      "undo-2",
      "pencil",
    ]);
  });

  it("tells an item moved to another status from the workflow and project the command changed", async () => {
    await drawn([
      entry("delete_status", [change("status_id", DOING, TODO)]),
      entry("set_project_workflow", [change("status_id", DOING, TODO)]),
      entry("delete_status", [change("statuses.s1.deleted", null, true)], {
        entity: { type: "workflow", id: "w1" },
      }),
      entry("set_project_workflow", [change("workflow_id", "w1", "w2")], {
        entity: { type: "node", id: "p1" },
      }),
    ]);
    expect(icons()).toEqual(["circle-dot", "circle-dot", "pencil", "pencil"]);
  });

  it("says a change of one property in one line, without the command", async () => {
    await says(entry("update_item", [change("priority", "urgent", "high")]), ["Priority: urgent → high"]);
    await says(entry("set_status", [change("status_id", TODO, DOING)]), ["Status: To do → In progress"]);
    await says(entry("set_assignees", [change(`assignee_ids.${ADA}`, null, true)]), ["Assigned Ada Lovelace"]);
    await says(
      entry("set_field_value", [change("fields.f-points", null, { type: "number", value: 2 })]),
      ["Points: 2"],
    );
  });

  it("lists several changes under one another, without the command", async () => {
    await says(entry("update_item", [change("priority", null, "high"), change("title", "A", "B")]), [
      "Priority: high",
      "Title: A → B",
    ]);
  });

  it("shows a created item with the values a person set, without its ID, key, kind and place", async () => {
    const created = [
      change(`assignee_ids.${ADA}`, null, true),
      change("due_date", null, "2026-04-02"),
      change("fields.f-points", null, { type: "number", value: 3 }),
      change("id", null, "01a2c67f-0000-7000-8000-000000000000"),
      change("key", null, "WEB-17"),
      change("kind", null, "task"),
      change("parent", null, "e1"),
      change("position", null, 0),
      change("rank", null, "80"),
      change("status_id", null, TODO),
      change("title", null, "Draft"),
    ];
    const expected = [
      "Created the item",
      "Assigned Ada Lovelace",
      `Due date: ${formatLocalDate("2026-04-02")}`,
      "Points: 3",
      "Status: To do",
      "Title: Draft",
    ];
    await says(entry("create_item", created), expected);
    // An item made by a CSV import is one command of a batch and reads the same.
    await says(entry("batch", created), expected);
  });

  it("says the counter a creation advanced on the project", async () => {
    await says(entry("create_item", [change("next_item_number", 1, 2)]), [
      "Created the item",
      "Item counter: 1 → 2",
    ]);
  });

  it("says an attachment that was added or removed once", async () => {
    await says(entry("add_attachment", [sized("attachments", { added: 1, removed: 0 })]), [
      "Added an attachment",
    ]);
    await says(entry("remove_attachment", [sized("attachments", { added: 0, removed: 1 })]), [
      "Removed an attachment",
    ]);
  });

  it("says a reorder once", async () => {
    await says(entry("reorder_item", [change("rank", "80", "7f")]), ["Reordered the item"]);
  });

  it("says why an item under a deleted or restored one changed", async () => {
    await says(entry("delete_item", [change("deleted_with", null, "e1")]), ["Deleted along with an ancestor"]);
    await says(entry("restore_item", [change("deleted_with", "e1", null)]), ["Restored the item"]);
  });

  it("keeps the command where it says more than the changes", async () => {
    await says(entry("normalize_keys", [change("key", "WEB-3", "WEB-7")]), [
      "Repaired the item key",
      "Key: WEB-3 → WEB-7",
    ]);
    await says(entry("delete_status", [change("status_id", DOING, TODO)]), [
      "delete_status",
      "Status: In progress → To do",
    ]);
  });

  it("shows a title change", async () => {
    await show(entry("update_item", [change("title", "Draft", "Final")]));
    await expect.element(text("Title: Draft → Final")).toBeInTheDocument();
  });

  it("shows a status change to a deleted status by its name", async () => {
    await show(entry("set_status", [change("status_id", DOING, LEGACY)]));
    await expect.element(text("Status: In progress → Legacy (deleted)")).toBeInTheDocument();
  });

  it("shows an assignee change with deleted people by name", async () => {
    await show(
      entry("set_assignees", [
        change(`assignee_ids.${ADA}`, null, true),
        change(`assignee_ids.${GONE}`, true, null),
      ]),
    );
    await expect.element(text("Assigned Ada Lovelace")).toBeInTheDocument();
    await expect.element(text("Unassigned Gone Person (deleted)")).toBeInTheDocument();
  });

  it("shows a custom field value with a deleted option by name", async () => {
    await show(
      entry("set_field_value", [
        change("fields.f-size", { type: "single_select", value: "f-size-o1" }, {
          type: "single_select",
          value: "f-size-o2",
        }),
      ]),
    );
    await expect.element(text("Size: Large → Small (deleted)")).toBeInTheDocument();
  });

  it("shows a url value as plain text and markup in a value as text", async () => {
    await show(
      entry("set_field_value", [
        change("fields.f-link", null, { type: "url", value: "https://example.com/a" }),
        change("fields.f-note", null, { type: "text", value: "<b>bold</b>" }),
      ]),
    );
    await expect.element(text("Link: https://example.com/a")).toBeInTheDocument();
    await expect.element(text("Note: <b>bold</b>")).toBeInTheDocument();
    expect(document.querySelector("a, b")).toBeNull();
  });

  it("says once which field was enabled or disabled for a project", async () => {
    await says(entry("enable_field_for_project", [change("field_ids.f-size", null, true)]), [
      "Field enabled: Size",
    ]);
    await says(entry("disable_field_for_project", [change("field_ids.f-size", true, null)]), [
      "Field disabled: Size",
    ]);
    await says(
      entry("batch", [
        change("field_ids.f-note", null, true),
        change("field_ids.f-size", true, null),
      ]),
      ["Field enabled: Note", "Field disabled: Size"],
    );
  });

  it("keeps the command's name over the list an older entry of an enabled field holds", async () => {
    await says(entry("enable_field_for_project", [change("field_ids", null, ["f-size"])]), [
      "enable_field_for_project",
      "field_ids: f-size",
    ]);
  });

  it("shows a move with its new place", async () => {
    await says(entry("move_item", [change("parent", "e1", "e2"), change("position", 0, 2)]), [
      "Moved under another parent",
      "Position: 1 → 3",
    ]);
  });

  it("shows a deletion and a restore", async () => {
    await says(entry("delete_item", [change("deleted", false, true)]), ["Deleted the item"]);
    await says(entry("restore_item", [change("deleted", true, false)]), ["Restored the item"]);
  });

  it("says a description edit once, with its size muted and not its text", async () => {
    await show(entry("set_description", [sized("description", { added: 13, removed: 7 })]));
    await expect
      .element(text("Edited the description (6 characters longer: 13 added, 7 removed)"))
      .toBeInTheDocument();
    expect(lines()).toEqual(["Edited the description (6 characters longer: 13 added, 7 removed)"]);
    const size = text("(6 characters longer: 13 added, 7 removed)").element();
    expect(getComputedStyle(size).color).not.toBe(getComputedStyle(size.parentElement!).color);
  });

  it("shows a system repair as the system's", async () => {
    await show(
      entry("normalize_ranks", [change("rank", "80", "7f")], {
        author: SYSTEM,
        author_kind: "system",
        client: "system",
      }),
    );
    await expect.element(text("System")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=badge]")).toHaveLength(0);
    expect(lines()).toEqual(["Repaired the order of items"]);
  });

  it("shows an unknown field by its raw name and an unknown command by its name", async () => {
    await show(entry("future_command", [change("mystery_field", 1, 2)]));
    await expect.element(text("future_command")).toBeInTheDocument();
    await expect.element(text("mystery_field: 1 → 2")).toBeInTheDocument();
  });

  it("shows an unknown author as unknown", async () => {
    await show(entry("update_item", [], { author_kind: "unknown", attribution: "unknown" }));
    await expect.element(text("Unknown author")).toBeInTheDocument();
  });

  it("shows a neutral placeholder, not the raw ID, while the names load", async () => {
    await show(entry("set_status", [change("status_id", TODO, DOING)]), namesIn("pending"));
    await expect.element(text("Status: … → …")).toBeInTheDocument();
    await expect.element(text("…")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(TODO);
    expect(document.body.textContent).not.toContain(PERSON);
  });

  it("shows unknown names when the lists failed", async () => {
    await show(entry("set_status", [change("status_id", TODO, DOING)]), namesIn("failed"));
    await expect.element(text("Status: unknown status → unknown status")).toBeInTheDocument();
    await expect.element(text("unknown person")).toBeInTheDocument();
  });

  it("shows a date value in the date format", async () => {
    await show(entry("update_item", [change("due_date", null, "2026-04-02")]));
    await expect.element(text(`Due date: ${formatLocalDate("2026-04-02")}`)).toBeInTheDocument();
  });
});
