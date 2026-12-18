// The dialogs and the sidebar are sized by the stylesheet; with it the sidebar is hidden below the
// `md` breakpoint, so the tests that need it run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { answersDrawn } from "@/test/answers-drawn";
import { field, installMockCore, node, refuse, workflow } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const STORAGE_ERROR = { kind: "storage", message: "the index could not be read" } as const;

/**
 * Two projects with the prefix KEEL (`p2` was created later, so it is the marked one), a workflow
 * with two statuses named Done (the one with the later rank is marked) and two fields named
 * Severity (the later one is marked).
 */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const later = node("p2", "project", "KEEL", "Website");
  later.audit = { ...later.audit, created_at: 1 };
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"), later);
  shell.state.workflows.push(
    workflow("w1", [
      { id: "s-todo", name: "To do", category: "todo", color: "#6b7280" },
      { id: "s-done", name: "Done", category: "done", color: "#22c55e" },
      { id: "s-done2", name: " done ", category: "done", color: "#22c55e" },
    ]),
  );
  const first = field("f1", "Severity", "text");
  const second = field("f2", "severity", "text");
  second.audit = { ...second.audit, created_at: 1 };
  shell.state.fields.push(first, second);
  return shell;
}

/** The same fixtures without a duplicate. */
function seedWithoutDuplicates(): Shell {
  const shell = seed();
  const [first, second] = shell.state.projects;
  if (first) first.key = "KEEL";
  if (second) second.key = "WEB";
  const [, , done2] = shell.state.workflows[0]?.statuses ?? [];
  if (done2) done2.name = "Archived";
  const [, other] = shell.state.fields;
  if (other) other.name = "Estimate";
  return shell;
}

/** Holds the answers of a call, keyed as in `state.gates`, until the returned function runs. */
function hold(shell: Shell, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

const sidebar = () => document.querySelector("[data-slot=sidebar]");
const website = () => page.getByRole("link", { name: /Website/ });
const keel = () => page.getByRole("link", { name: "KEEL Keel", exact: true });
const prefixBadges = () => page.getByText("Duplicate prefix", { exact: true });
const nameBadges = () => page.getByText("Duplicate name", { exact: true });
const hint = () => page.getByText("Duplicates could not be checked.", { exact: false });
/** The hint on the page itself: the sidebar is in the DOM, hidden by the stylesheet, and has its own. */
const pageHint = () => page.getByRole("main").getByText("Duplicates could not be checked.", { exact: false });
const workflowPageHint = () =>
  page.getByRole("main").getByText("Warnings about this workflow could not be checked.", { exact: false });
/** The "…" menu of the To do row, where its Rename now is: the row is on the page once it shows. */
const toDo = () => page.getByRole("button", { name: "To do actions", exact: true });

const commandsOf = (shell: Shell, key: string) =>
  shell.callsOf(key).map((call) => (call.payload as { command: unknown }).command);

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

describe("a duplicate prefix", () => {
  it("is marked in the sidebar on the later project only", async () => {
    const shell = seed();
    await renderApp();
    await expect.element(website().getByText("Duplicate prefix", { exact: true })).toBeInTheDocument();
    await expect.poll(() => prefixBadges().elements().length).toBe(1);
    expect(sidebar()?.querySelector("a[href*=p1]")?.textContent).not.toContain("Duplicate");
    // One request for the workspace's markers, not one per project.
    expect(shell.callsOf("core_query:markers")).toHaveLength(1);
    expect((shell.callsOf("core_query:markers")[0]?.payload as { query: unknown }).query).toEqual({
      type: "markers",
      nodes: null,
    });
  });

  it("shows an alert in the header of the marked project, and none on the other one", async () => {
    seed();
    await renderApp("/projects/p2/list");
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Change key prefix…", exact: true }))
      .toBeInTheDocument();
    await cleanup();
    await renderApp("/projects/p1/list");
    await expect.element(keel()).toBeInTheDocument();
    await expect.element(prefixBadges()).toBeInTheDocument();
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).not.toBeInTheDocument();
  });

  it("is cleared by the dialog of the alert: it sends SetProjectKeyPrefix, and the marker leaves after the refetch", async () => {
    const shell = seed();
    await renderApp("/projects/p2/list");
    await page.getByRole("button", { name: "Change key prefix…", exact: true }).click();
    await page.getByRole("textbox", { name: "Key prefix", exact: true }).fill("site");
    await page.getByRole("button", { name: "Change key prefix", exact: true }).click();

    await expect.poll(() => commandsOf(shell, "core_execute:set_project_key_prefix").length).toBe(1);
    expect(commandsOf(shell, "core_execute:set_project_key_prefix")[0]).toEqual({
      type: "set_project_key_prefix",
      project: "p2",
      key_prefix: "site",
    });
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).not.toBeInTheDocument();
    await expect.element(prefixBadges()).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "SITE Website", exact: true })).toBeInTheDocument();
  });

  it("is cleared the same way from the menu of the marked project", async () => {
    const shell = seed();
    await renderApp();
    await expect.element(website()).toBeInTheDocument();
    await website().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Change key prefix…", exact: true }).click();
    await page.getByRole("textbox", { name: "Key prefix", exact: true }).fill("site");
    await page.getByRole("button", { name: "Change key prefix", exact: true }).click();
    await expect.element(prefixBadges()).not.toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:set_project_key_prefix")).toHaveLength(1);
  });

  it("shows no badge and no alert while the markers load", async () => {
    const shell = seed();
    const release = hold(shell, "core_query:markers");
    await renderApp("/projects/p2/list");
    await expect.element(page.getByRole("heading", { level: 1, name: "Website" })).toBeInTheDocument();
    await expect.element(website()).toBeInTheDocument();
    expect(shell.callsOf("core_query:markers")).toHaveLength(1);
    await expect.element(prefixBadges()).not.toBeInTheDocument();
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).not.toBeInTheDocument();
    release();
    await expect.element(prefixBadges()).toBeInTheDocument();
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).toBeInTheDocument();
  });

  it("shows no badge and no alert in a workspace without duplicates", async () => {
    const shell = seedWithoutDuplicates();
    const { client } = await renderApp("/projects/p2/list");
    await expect.element(website()).toBeInTheDocument();
    await expect.poll(() => shell.callsOf("core_query:markers").length).toBe(1);
    await expect.element(page.getByRole("heading", { level: 1, name: "Website" })).toBeInTheDocument();
    // The request is out; what its answer would draw is ruled out once the answer is drawn.
    await answersDrawn(client);
    expect(prefixBadges().elements()).toHaveLength(0);
    expect(page.getByText("Duplicate key prefix", { exact: true }).elements()).toHaveLength(0);
    expect(hint().elements()).toHaveLength(0);
  });

  it("keeps the pages working when the markers fail, says so, and marks the project once a retry succeeds", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    // The start page has only the sidebar asking for the markers: a second view that starts
    // asking would read an errored query again by itself.
    await renderApp();
    await expect.element(hint()).toBeInTheDocument();
    await expect.element(website()).toBeInTheDocument();
    await expect.element(keel()).toBeInTheDocument();
    await expect.element(prefixBadges()).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(prefixBadges()).toBeInTheDocument();
    await expect.element(hint()).not.toBeInTheDocument();
  });
});

describe("a duplicate status name", () => {
  // The sidebar is hidden below the `md` breakpoint: its hint and badges are not on the page.
  beforeEach(async () => {
    await page.viewport(640, 480);
  });

  it("is marked on the later status only, and Rename… sends RenameStatus, after which the badge leaves", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await expect.poll(() => nameBadges().elements().length).toBe(1);
    const marked = page.getByRole("listitem").filter({ hasText: "Duplicate name" });
    await expect.element(marked.getByText("done", { exact: true })).toBeInTheDocument();
    await marked.getByRole("button", { name: "Rename…", exact: true }).click();

    // The rename dialog of the editor, not another one.
    await expect.element(page.getByRole("dialog", { name: "Rename status" })).toBeInTheDocument();
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("Archived");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.poll(() => commandsOf(shell, "core_execute:rename_status").length).toBe(1);
    expect(commandsOf(shell, "core_execute:rename_status")[0]).toEqual({
      type: "rename_status",
      status: "s-done2",
      name: "Archived",
    });
    await expect.element(nameBadges()).not.toBeInTheDocument();
    await expect.element(page.getByText("Archived", { exact: true })).toBeInTheDocument();
  });

  it("shows no badge while the markers load, none without duplicates, and a hint when they fail", async () => {
    const shell = seed();
    const release = hold(shell, "core_query:markers");
    await renderApp("/settings/workflows/w1");
    await expect.element(toDo()).toBeInTheDocument();
    await expect.element(nameBadges()).not.toBeInTheDocument();
    release();
    await expect.element(nameBadges()).toBeInTheDocument();
    await cleanup();

    const plain = seedWithoutDuplicates();
    const second = await renderApp("/settings/workflows/w1");
    await expect.element(toDo()).toBeInTheDocument();
    await expect.element(page.getByText("Archived", { exact: true })).toBeInTheDocument();
    await expect.poll(() => plain.callsOf("core_query:markers").length).toBe(1);
    await answersDrawn(second.client);
    expect(nameBadges().elements()).toHaveLength(0);
    expect(hint().elements()).toHaveLength(0);
    await cleanup();

    const failing = seed();
    failing.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    await renderApp("/settings/workflows/w1");
    await expect.element(workflowPageHint()).toBeInTheDocument();
    await expect.element(toDo()).toBeInTheDocument();
    await expect.element(nameBadges()).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(nameBadges()).toBeInTheDocument();
    await expect.element(hint()).not.toBeInTheDocument();
  });
});

describe("a duplicate field name", () => {
  beforeEach(async () => {
    await page.viewport(640, 480);
  });

  it("is marked in the list on the later field only, and Rename… sends RenameField, after which the badge leaves", async () => {
    const shell = seed();
    await renderApp("/settings/fields");
    await expect.poll(() => nameBadges().elements().length).toBe(1);
    const marked = page.getByRole("listitem").filter({ hasText: "Duplicate name" });
    await expect.element(marked.getByText("severity", { exact: true })).toBeInTheDocument();
    await marked.getByRole("button", { name: "Rename…", exact: true }).click();

    await expect.element(page.getByRole("dialog", { name: "Rename field" })).toBeInTheDocument();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Priority");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.poll(() => commandsOf(shell, "core_execute:rename_field").length).toBe(1);
    expect(commandsOf(shell, "core_execute:rename_field")[0]).toEqual({
      type: "rename_field",
      field: "f2",
      name: "Priority",
    });
    await expect.element(nameBadges()).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Priority", exact: true })).toBeInTheDocument();
  });

  it("is marked on the page of the later field, and not on the other one", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f2");
    await expect.element(page.getByRole("heading", { level: 1, name: "severity" })).toBeInTheDocument();
    await expect.element(nameBadges()).toBeInTheDocument();
    await cleanup();
    const { client } = await renderApp("/settings/fields/f1");
    await expect.element(page.getByRole("heading", { level: 1, name: "Severity" })).toBeInTheDocument();
    await expect.poll(() => shell.callsOf("core_query:markers").length).toBe(2);
    await answersDrawn(client);
    expect(nameBadges().elements()).toHaveLength(0);
  });

  it("shows no badge while the markers load, none without duplicates, and a hint when they fail", async () => {
    const shell = seed();
    const release = hold(shell, "core_query:markers");
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
    await expect.element(nameBadges()).not.toBeInTheDocument();
    release();
    await expect.element(nameBadges()).toBeInTheDocument();
    await cleanup();

    const plain = seedWithoutDuplicates();
    const second = await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Estimate", exact: true })).toBeInTheDocument();
    await expect.poll(() => plain.callsOf("core_query:markers").length).toBe(1);
    await answersDrawn(second.client);
    expect(nameBadges().elements()).toHaveLength(0);
    expect(hint().elements()).toHaveLength(0);
    await cleanup();

    const failing = seed();
    failing.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    await renderApp("/settings/fields");
    await expect.element(pageHint()).toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "severity", exact: true })).toBeInTheDocument();
    await expect.element(nameBadges()).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(nameBadges()).toBeInTheDocument();
    await expect.element(hint()).not.toBeInTheDocument();
  });
});

describe("the fixes of a duplicate in a read-only workspace", () => {
  it("disables the key prefix button of the alert and the Rename… button of a status and of a field", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/projects/p2/list");
    await expect.element(page.getByText("Duplicate key prefix", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Change key prefix…", exact: true }))
      .toBeDisabled();
    await cleanup();

    await page.viewport(640, 480);
    await renderApp("/settings/workflows/w1");
    await expect.poll(() => nameBadges().elements().length).toBe(1);
    await expect
      .element(page.getByRole("listitem").filter({ hasText: "Duplicate name" }).getByRole("button", { name: "Rename…", exact: true }))
      .toBeDisabled();
    await cleanup();

    await renderApp("/settings/fields");
    await expect.poll(() => nameBadges().elements().length).toBe(1);
    await expect
      .element(page.getByRole("listitem").filter({ hasText: "Duplicate name" }).getByRole("button", { name: "Rename…", exact: true }))
      .toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

