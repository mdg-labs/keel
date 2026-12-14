// The timeline line and the icons are laid out by the stylesheet.
import "@/styles/globals.css";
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

describe("a history entry", () => {
  it("shows who, which command and when, with the time relative", async () => {
    const item = entry("set_status", [change("status_id", TODO, DOING)], {
      author: ADA,
      ts: Date.now() - 2 * 3_600_000 - 60_000,
    });
    await show(item);
    await expect.element(text("Ada Lovelace")).toBeInTheDocument();
    await expect.element(text("Changed the status")).toBeInTheDocument();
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
    const kinds = [
      entry("create_item", [change("title", null, "Draft")]),
      entry("update_item", [change("title", "A", "B")]),
      entry("move_item", [change("parent", "e1", "e2")]),
      entry("delete_item", [change("deleted", false, true)]),
      entry("restore_item", [change("deleted", true, false)]),
    ];
    await render(
      <ol>
        {kinds.map((item) => (
          <HistoryEntryView entry={item} key={item.command_id} names={readyNames()} />
        ))}
      </ol>,
    );
    const icons = [...document.querySelectorAll("[data-slot=history-entry] > div:first-child > svg")].map(
      (icon) => icon.getAttribute("class")?.match(/lucide-([\w-]+)/)?.[1],
    );
    expect(icons).toEqual(["plus", "pencil", "move", "trash", "undo-2"]);
    for (const icon of document.querySelectorAll("[data-slot=history-entry] svg")) {
      expect(icon.getAttribute("aria-hidden")).toBe("true");
      expect(icon.getBoundingClientRect().width).toBe(14);
    }
    const lines = [...document.querySelectorAll<HTMLElement>("[data-slot=history-line]")];
    expect(lines.map((line) => getComputedStyle(line).display !== "none")).toEqual([
      true,
      true,
      true,
      true,
      false,
    ]);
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
    await expect.element(text("System")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=badge]")).toHaveLength(0);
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
