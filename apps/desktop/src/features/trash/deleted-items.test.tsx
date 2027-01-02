import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { formatRelative, formatTimestamp } from "@/features/history/format-time";
import { renderApp } from "@/features/shell/render-app";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { installMatchMedia } from "@/test/match-media";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMockCore, node, PERSON, person, refuse, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { DeletedItems } from "./deleted-items";

type Shell = ReturnType<typeof installMockCore>;

const NOT_DELETED = "invalid: item i2 is not deleted";
const ANCESTOR_DELETED = "invalid: i3 is hidden: its ancestor i1 is deleted";
const READ_ONLY =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

const DAY = 24 * 60 * 60 * 1000;
const T0 = Date.UTC(2026, 11, 1, 12, 0, 0);

/** An item that was deleted by `by` at `at`, and last changed at `changed`. */
function deleted(
  id: string,
  key: string,
  title: string,
  changed: number,
  at: number,
  by = PERSON,
  cascadedFrom?: string,
): Node_Serialize {
  const item = node(id, "task", key, title);
  item.audit = { ...item.audit, updated_at: changed };
  item.tombstone =
    cascadedFrom === undefined
      ? { deleted_at: at, deleted_by: by }
      : { deleted_at: at, deleted_by: by, cascaded_from: cascadedFrom };
  return item;
}

/**
 * The project `KEEL`, the people `Me` and `Ada` (and a deleted `Gone`), the live task `i0`, and
 * deleted ones: `i1` (by Ada), `i2` (by Me), `i3` (hidden by the deletion of `i1`, deleted with it)
 * and `i4` (by Gone, deleted last). The last change runs the other way round: `i4` was changed
 * longest ago and `i1` most recently, so an order by it is not the order of the deletions.
 */
function seed(): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.people.push(
    person(PERSON, "Me"),
    person("u1", "Ada Lovelace"),
    person("u2", "Gone Person", true),
  );
  shell.state.items.push(
    node("i0", "task", "KEEL-1", "Still here"),
    deleted("i3", "KEEL-4", "Child of the old epic", T0 + 2, T0 + 10 * DAY, "u1", "i1"),
    deleted("i1", "KEEL-2", "Old epic", T0 + 4, T0 + 10 * DAY, "u1"),
    deleted("i2", "KEEL-3", "Stale task", T0 + 3, T0 + 11 * DAY),
    deleted("i4", "KEEL-5", "Latest removal", T0 + 1, T0 + 12 * DAY, "u2"),
  );
  return shell;
}

const restoreButton = (title: string) =>
  page.getByRole("button", { name: `Restore ${title}`, exact: true });

const commandsOf = (shell: Shell, key: string) =>
  shell.callsOf(key).map((call) => (call.payload as { command: unknown }).command);

const itemRows = () => [...document.querySelectorAll("[aria-label=\"Deleted items\"] [role=row]")];

/** The titles of the rows of the trash, in order. */
const rowTitles = () =>
  itemRows().map((row) => row.querySelectorAll("[role=cell]")[2]?.textContent ?? "");

function hold(shell: Shell, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => {
    shell.state.gates.delete(key);
    release();
  };
}

beforeEach(async () => {
  await page.viewport(1024, 768);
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

describe("the items section of the trash", () => {
  it("is on the trash page, under the deleted projects", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    await expect
      .element(page.getByRole("heading", { level: 2, name: "Items", exact: true }))
      .toBeInTheDocument();
    const headings = [...document.querySelectorAll("h2")].map((heading) => heading.textContent);
    expect(headings).toEqual(["Projects", "Items", "Views"]);
  });

  it("asks for the deleted items of the workspace, newest first", async () => {
    const shell = seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    const query = (shell.callsOf("core_query:items")[0]?.payload as { query: Record<string, unknown> })
      .query;
    expect(query).toMatchObject({
      type: "items",
      include_deleted: true,
      sort: [{ key: { type: "deleted_at" }, direction: "descending" }],
      page: { offset: 0 },
    });
    expect(JSON.stringify(query.filter)).toContain('{"type":"deleted","deleted":true}');
    expect(JSON.stringify(query.filter)).toContain('"kinds":["epic","task","subtask"]');
  });

  it("lists the deleted items, newest first, with who deleted each and when", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    // The item changed longest ago was deleted last and is first. The two deleted together tie; the
    // mock keeps its fixtures' order for them, as the core orders ties by rank and ID.
    expect(rowTitles()).toEqual(["Latest removal", "Stale task", "Child of the old epic", "Old epic"]);
    expect(page.getByText("Still here").elements()).toEqual([]);

    const rows = itemRows().map((row) => row.textContent ?? "");
    expect(rows[0]).toContain(`Deleted by Gone Person, ${formatRelative(T0 + 12 * DAY)}`);
    expect(rows[0]).toContain("Keel");
    expect(rows[0]).toContain("KEEL-5");
    expect(rows[1]).toContain(`Deleted by Me, ${formatRelative(T0 + 11 * DAY)}`);
    expect(rows[3]).toContain(`Deleted by Ada Lovelace, ${formatRelative(T0 + 10 * DAY)}`);
    await expect.element(page.getByText("4 of 4", { exact: true })).toBeInTheDocument();
  });

  it("restores an item: RestoreItem is sent and the item leaves the trash", async () => {
    const shell = seed();
    await renderApp("/trash");
    await restoreButton("Stale task").click();
    await expect.poll(() => commandsOf(shell, "core_execute:restore_item").length).toBe(1);
    expect(commandsOf(shell, "core_execute:restore_item")[0]).toEqual({
      type: "restore_item",
      id: "i2",
    });
    await expect.element(restoreButton("Stale task")).not.toBeInTheDocument();
    await expect.element(restoreButton("Old epic")).toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });

  it("offers no restore for an item that is hidden by an item above it, and says so, linking to it", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Old epic")).toBeInTheDocument();
    expect(restoreButton("Child of the old epic").elements()).toEqual([]);
    await expect
      .element(page.getByText("Deleted with", { exact: false }))
      .toBeInTheDocument();
    const link = page.getByRole("button", { name: "KEEL-2 Old epic", exact: true });
    await expect.element(link).toBeInTheDocument();
    await link.click();
    await expect.poll(() => document.activeElement?.id).toBe("deleted-item-i1");
  });

  it("brings the page of the item above it in, when it is not loaded yet", async () => {
    seed();
    await renderWithCore(<DeletedItems pageSize={3} />);
    await expect.element(page.getByText("3 of 4", { exact: true })).toBeInTheDocument();
    expect(document.getElementById("deleted-item-i1")).toBeNull();
    await page.getByRole("button", { name: "KEEL-2 Old epic", exact: true }).click();
    await expect.poll(() => document.activeElement?.id).toBe("deleted-item-i1");
    await expect.element(page.getByText("4 of 4", { exact: true })).toBeInTheDocument();
  });

  it("shows the refusal of a restore of an item that is not deleted, and keeps it listed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_item",
      refuse({ kind: "validation", message: NOT_DELETED }),
    );
    await renderApp("/trash");
    await restoreButton("Stale task").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(`KEEL-3 was not restored: ${NOT_DELETED}`);
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();

    await restoreButton("Stale task").click();
    await expect.element(restoreButton("Stale task")).not.toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });

  it("does not say that an item was not restored when that cannot be told", async () => {
    const shell = seed();
    shell.state.writeFails.set("core_execute:restore_item", "unknown");
    await renderApp("/trash");
    await restoreButton("Stale task").click();
    await expect
      .poll(() => page.getByRole("alert").query()?.textContent)
      .toContain("It is not known whether KEEL-3 was restored: storage: ");
  });

  it("shows the refusal of a restore under a deleted ancestor", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_item",
      refuse({ kind: "validation", message: ANCESTOR_DELETED }),
    );
    await renderApp("/trash");
    await restoreButton("Old epic").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(`KEEL-2 was not restored: ${ANCESTOR_DELETED}`);
    await expect.element(restoreButton("Old epic")).toBeInTheDocument();
  });

  it("shows a read-only workspace's refusal as a message", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_item",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    await renderApp("/trash");
    await restoreButton("Stale task").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(`KEEL-3 was not restored: ${READ_ONLY}`);
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
  });
});

describe("the trash in a read-only workspace", () => {
  it("lists what is deleted, disables every restore and sends nothing", async () => {
    const shell = seed();
    const { client } = await renderWithCore(<DeletedItems />);
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(page.getByText("Stale task", { exact: true })).toBeInTheDocument();
    expect(rowTitles()).toEqual(["Latest removal", "Stale task", "Child of the old epic", "Old epic"]);
    await expect.element(restoreButton("Old epic")).toBeDisabled();
    await expect.element(restoreButton("Stale task")).toBeDisabled();
    await expect.element(restoreButton("Latest removal")).toBeDisabled();
    await restoreButton("Stale task").click({ force: true });
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(page.getByRole("alert").elements()).toEqual([]);
  });

  it("keeps the restore actions enabled in a writable workspace", async () => {
    seed();
    await renderWithCore(<DeletedItems />);
    await expect.element(restoreButton("Stale task")).toBeEnabled();
  });
});

describe("what deleting an item shows in the trash", () => {
  it("lists a deleted item with its marked descendants, and restoring it brings them all back", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    shell.state.people.push(person(PERSON, "Me"));
    shell.state.items.push(
      node("e1", "epic", "KEEL-1", "Plan"),
      node("t1", "task", "KEEL-2", "Notes"),
    );
    shell.state.parents.set("t1", "e1");
    const { execute } = await import("@/lib/core");
    await renderApp("/trash");
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();

    await execute({ type: "delete_item", id: "e1" });
    await expect.element(restoreButton("Plan")).toBeInTheDocument();
    expect(restoreButton("Notes").elements()).toEqual([]);
    await expect.element(page.getByText("Deleted with", { exact: false })).toBeInTheDocument();

    await restoreButton("Plan").click();
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();
    expect(shell.state.items.map((item) => item.tombstone)).toEqual([null, null]);
  });
});

describe("the states of the deleted items", () => {
  it("shows a loading state while the items are read", async () => {
    const shell = seed();
    const release = hold(shell, "core_query:items");
    await renderApp("/trash");
    await expect
      .element(page.getByRole("status", { name: "Loading deleted items" }))
      .toBeInTheDocument();
    release();
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading deleted items" }))
      .not.toBeInTheDocument();
  });

  it("shows an empty state when nothing is deleted", async () => {
    const shell = seed();
    shell.state.items = [node("i0", "task", "KEEL-1", "Still here")];
    await renderApp("/trash");
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("table").elements()).toEqual([]);
  });

  it("shows an error state with a retry", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await renderApp("/trash");
    await expect
      .element(page.getByText("The deleted items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is not readable")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    await expect
      .element(page.getByText("The deleted items could not be loaded", { exact: true }))
      .not.toBeInTheDocument();
  });
});

describe("a failed refresh of an empty list of deleted items", () => {
  it("shows the error with a retry and keeps the section, and the retry loads the list again", async () => {
    const shell = seed();
    shell.state.items = [node("i0", "task", "KEEL-1", "Still here")];
    const { client } = await renderApp("/trash");
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();

    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await client.invalidateQueries({ queryKey: [CORE_QUERY_KEY] });
    await expect
      .element(page.getByText("The deleted items could not be refreshed", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is not readable")).toBeInTheDocument();
    expect(page.getByText("Nothing deleted", { exact: true }).elements()).toEqual([]);
    await expect.element(page.getByText("No deleted projects", { exact: true })).toBeInTheDocument();

    shell.state.items.push(deleted("i5", "KEEL-6", "Fresh removal", T0, T0 + DAY));
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(restoreButton("Fresh removal")).toBeInTheDocument();
    await expect
      .element(page.getByText("The deleted items could not be refreshed", { exact: true }))
      .not.toBeInTheDocument();
  });
});

describe("the paging of the deleted items", () => {
  it("loads the next page on Load more", async () => {
    const shell = seed();
    await renderWithCore(<DeletedItems pageSize={3} />);
    await expect.element(page.getByText("3 of 4", { exact: true })).toBeInTheDocument();
    expect(restoreButton("Old epic").elements()).toEqual([]);
    await page.getByRole("button", { name: "Load more", exact: true }).click();
    await expect.element(restoreButton("Old epic")).toBeInTheDocument();
    await expect.element(page.getByText("4 of 4", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("button", { name: "Load more", exact: true }).elements()).toEqual([]);
    expect(
      shell
        .callsOf("core_query:items")
        .map((call) => (call.payload as { query: { page: { offset: number } } }).query.page.offset),
    ).toEqual([0, 3]);
  });

  it("does not offer Load more while the loaded pages are being refreshed", async () => {
    const shell = seed();
    await renderWithCore(<DeletedItems pageSize={3} />);
    await expect.element(page.getByRole("button", { name: "Load more", exact: true })).toBeInTheDocument();

    const release = hold(shell, "core_query:items");
    await shell.emitChange([{ type: "item", id: "i2" }]);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBe(2);
    await expect
      .element(page.getByRole("button", { name: "Load more", exact: true }))
      .not.toBeInTheDocument();

    release();
    await expect.element(page.getByRole("button", { name: "Load more", exact: true })).toBeInTheDocument();
  });

  it("shows a failed next page with a retry that asks for that page again", async () => {
    const shell = seed();
    await renderWithCore(<DeletedItems pageSize={3} />);
    await expect.element(page.getByRole("button", { name: "Load more", exact: true })).toBeInTheDocument();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await page.getByRole("button", { name: "Load more", exact: true }).click();
    await expect
      .element(page.getByText("The next deleted items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("button", { name: "Load more", exact: true }).elements()).toEqual([]);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(restoreButton("Old epic")).toBeInTheDocument();
  });
});

describe("the rows of the trash", () => {
  const rect = (element: Element) => element.getBoundingClientRect();

  it("are 32 px rows with the key, the kind, the title, the project and who deleted it, and no table", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    expect(document.querySelector("table")).toBeNull();
    const rows = itemRows();
    expect(rows).toHaveLength(4);
    // The row of an item that was hidden by its parent's deletion also carries a note line.
    const plain = rows.filter((row) => !row.textContent?.includes("Deleted with"));
    expect(plain).toHaveLength(3);
    for (const row of plain) {
      expect(rect(row).height).toBe(32);
      expect(getComputedStyle(row).borderBottomWidth).toBe("1px");
    }
    const first = rows[0] as Element;
    expect(first.querySelector("[data-slot=item-key]")?.textContent).toBe("KEEL-5");
    expect(first.querySelector("[data-slot=kind-icon]")?.getAttribute("aria-label")).toBe("Task");
    expect(first.querySelectorAll("[role=cell]")[3]?.textContent).toBe("Keel");
    expect(first.querySelector("[data-slot=badge]")).toBeNull();
    expect(rect(first.querySelector("button") as Element).height).toBeLessThanOrEqual(28);
  });

  it("show the deletion time exactly on hover", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    const when = itemRows()[1]?.querySelector("[title]");
    expect(when?.getAttribute("title")).toBe(formatTimestamp(T0 + 11 * DAY));
  });

  it("have a 28 px section header with a count, and a section with nothing in it says so in one line", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Stale task")).toBeInTheDocument();
    const headers = [...document.querySelectorAll("[data-slot=section-header]")];
    expect(headers.map((header) => header.textContent)).toEqual(["Projects0", "Items4", "Views0"]);
    for (const header of headers) expect(rect(header).height).toBe(28);
    await expect.element(page.getByText("No deleted projects", { exact: true })).toBeInTheDocument();
  });

  it("show the shared empty state, once, when nothing at all is deleted", async () => {
    const shell = seed();
    shell.state.items = [node("i0", "task", "KEEL-1", "Still here")];
    await renderApp("/trash");
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=empty-state]")).toHaveLength(1);
    expect(document.querySelectorAll("[data-slot=section-header]")).toHaveLength(0);
  });

  it("keep their sections while one of them cannot be read, instead of an empty state", async () => {
    const shell = seed();
    shell.state.items = [node("i0", "task", "KEEL-1", "Still here")];
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await renderApp("/trash");
    await expect
      .element(page.getByText("The deleted items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Nothing deleted", { exact: true }).elements()).toEqual([]);
    await expect.element(page.getByText("No deleted projects", { exact: true })).toBeInTheDocument();
  });
});
