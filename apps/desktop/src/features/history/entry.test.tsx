import { afterEach, describe, expect, it } from "vitest";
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

describe("a history entry", () => {
  it("shows who, which client, when and which command", async () => {
    const item = entry("set_status", [change("status_id", TODO, DOING)], {
      author: ADA,
      author_kind: "agent",
      client: "mcp",
    });
    await show(item);
    await expect.element(text("Ada Lovelace")).toBeInTheDocument();
    await expect.element(text("Agent")).toBeInTheDocument();
    await expect.element(text("mcp")).toBeInTheDocument();
    await expect.element(text("Changed the status")).toBeInTheDocument();
    await expect.element(text(formatTimestamp(item.ts))).toBeInTheDocument();
    expect(document.querySelector("time")?.getAttribute("datetime")).toBe(
      new Date(item.ts).toISOString(),
    );
  });

  it("shows a created item with its first values", async () => {
    await show(
      entry("create_item", [
        change("kind", null, "task"),
        change("title", null, "Draft"),
        change("status_id", null, TODO),
        change("parent", null, "e1"),
        change("position", null, 0),
        change(`assignee_ids.${ADA}`, null, true),
      ]),
    );
    await expect.element(text("Created the item")).toBeInTheDocument();
    await expect.element(text("Title: Draft")).toBeInTheDocument();
    await expect.element(text("Status: To do")).toBeInTheDocument();
    await expect.element(text("Placed under a parent")).toBeInTheDocument();
    await expect.element(text("Position: 1")).toBeInTheDocument();
    await expect.element(text("Assigned Ada Lovelace")).toBeInTheDocument();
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

  it("shows a move with its new place", async () => {
    await show(entry("move_item", [change("parent", "e1", "e2"), change("position", 0, 2)]));
    await expect.element(text("Moved the item")).toBeInTheDocument();
    await expect.element(text("Moved under another parent")).toBeInTheDocument();
    await expect.element(text("Position: 1 → 3")).toBeInTheDocument();
  });

  it("shows a deletion and a restore", async () => {
    await show(entry("delete_item", [change("deleted", false, true)]));
    await show(entry("restore_item", [change("deleted", true, false)]));
    await expect.element(text("Deleted")).toBeInTheDocument();
    await expect.element(text("Restored")).toBeInTheDocument();
  });

  it("shows a description edit by its size, not its text", async () => {
    await show(entry("set_description", [sized("description", { added: 13, removed: 7 })]));
    await expect
      .element(text("Edited the description (6 characters longer: 13 added, 7 removed)"))
      .toBeInTheDocument();
  });

  it("shows a system repair as the system's", async () => {
    await show(
      entry("normalize_ranks", [change("rank", "80", "7f")], {
        author: SYSTEM,
        author_kind: "system",
        client: "system",
      }),
    );
    // The name and the kind badge both read "System".
    await expect.element(text("System").first()).toBeInTheDocument();
    await expect.element(text("System").nth(1)).toBeInTheDocument();
    await expect.element(text("Repaired the order of items")).toBeInTheDocument();
    await expect.element(text("Order changed")).toBeInTheDocument();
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
