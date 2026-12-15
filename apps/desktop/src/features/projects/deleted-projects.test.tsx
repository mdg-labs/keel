import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, PERSON, refuse } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { DeletedProjects } from "./deleted-projects";

type Shell = ReturnType<typeof installMockCore>;

const NOT_DELETED = "invalid: project p2 is not deleted";
const READ_ONLY =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

/** A shell with the live project `KEEL` and the deleted `WEB` and `OLD`. */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const deleted = (id: string, key: string, title: string) => {
    const project = node(id, "project", key, title);
    project.tombstone = { deleted_at: 0, deleted_by: PERSON };
    return project;
  };
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    deleted("p2", "WEB", "Website"),
    deleted("p3", "OLD", "Old thing"),
  );
  return shell;
}

const restoreButton = (title: string) =>
  page.getByRole("button", { name: `Restore ${title}`, exact: true });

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

describe("the projects section of the trash", () => {
  it("lists the deleted projects only, asking for deleted ones", async () => {
    const shell = seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Website")).toBeInTheDocument();
    await expect.element(restoreButton("Old thing")).toBeInTheDocument();
    expect(restoreButton("Keel").elements()).toEqual([]);
    expect(
      shell
        .callsOf("core_query:list_projects")
        .map((call) => (call.payload as { query: { include_deleted?: boolean } }).query.include_deleted),
    ).toContain(true);
    await expect
      .element(page.getByRole("heading", { level: 2, name: "Projects", exact: true }))
      .toBeInTheDocument();
  });

  it("restores a project: it leaves the trash and returns to the sidebar", async () => {
    const shell = seed();
    await renderApp("/trash");
    const restored = page.getByRole("link", { name: "WEB Website", exact: true });
    // The sidebar lists its projects from one answer: once Keel is there, a Website that was
    // going to be there is too.
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
    expect(restored.elements()).toEqual([]);
    await restoreButton("Website").click();

    await expect.poll(() => commandsOf(shell, "core_execute:restore_project").length).toBe(1);
    expect(commandsOf(shell, "core_execute:restore_project")[0]).toEqual({
      type: "restore_project",
      id: "p2",
    });
    await expect.element(restored).toBeInTheDocument();
    await expect.element(restoreButton("Website")).not.toBeInTheDocument();
    await expect.element(restoreButton("Old thing")).toBeInTheDocument();
  });

  it("shows a refused restore under the list and keeps the project listed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_project",
      refuse({ kind: "validation", message: NOT_DELETED }),
    );
    await renderApp("/trash");
    await restoreButton("Website").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(NOT_DELETED);
    await expect.element(restoreButton("Website")).toBeInTheDocument();

    await restoreButton("Website").click();
    await expect.element(restoreButton("Website")).not.toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });

  it("shows a read-only workspace as a toast and keeps the project listed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_project",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    await renderApp("/trash");
    await restoreButton("Website").click();
    await expect.element(page.getByText("This workspace is read-only", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(READ_ONLY, { exact: true })).toBeInTheDocument();
    await expect.element(restoreButton("Website")).toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });
});

describe("the states of the deleted projects", () => {
  it("shows a loading state while the projects are read", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_projects",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderWithCore(<DeletedProjects />);
    await expect
      .element(page.getByRole("status", { name: "Loading deleted projects", exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("No deleted projects").elements()).toEqual([]);
    release();
    await expect.element(restoreButton("Website")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading deleted projects", exact: true }))
      .not.toBeInTheDocument();
  });

  it("says when no project is deleted", async () => {
    const shell = seed();
    shell.state.projects.splice(1);
    await renderWithCore(<DeletedProjects />);
    await expect.element(page.getByText("No deleted projects", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("button", { name: /^Restore/ }).elements()).toEqual([]);
  });

  it("shows why the projects could not be read, never an empty list, and reads them again on a retry", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "The projects could not be read." }),
    );
    await renderWithCore(<DeletedProjects />);
    await expect.element(page.getByText("The projects could not be read.")).toBeInTheDocument();
    await expect
      .element(page.getByText("The deleted projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("No deleted projects").elements()).toEqual([]);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(restoreButton("Website")).toBeInTheDocument();
    expect(page.getByText("The projects could not be read.").elements()).toEqual([]);
  });
});

describe("the rows of the deleted projects", () => {
  it("are 32 px rows with the key and the name, under a 28 px header with the count, and no table", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Website")).toBeInTheDocument();
    expect(document.querySelector("table")).toBeNull();
    const rows = [...document.querySelectorAll("[aria-label='Deleted projects'] [role=row]")];
    expect(rows.map((row) => row.querySelector("[data-slot=item-key]")?.textContent)).toEqual([
      "WEB",
      "OLD",
    ]);
    for (const row of rows) expect(row.getBoundingClientRect().height).toBe(32);
    const header = document.querySelector("[data-slot=section-header]");
    expect(header?.textContent).toBe("Projects2");
    expect(header?.getBoundingClientRect().height).toBe(28);
  });
});

describe("the deleted projects in a read-only workspace", () => {
  it("are listed with their Restore buttons disabled", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/trash");
    await expect.element(restoreButton("Website")).toBeDisabled();
    await expect.element(restoreButton("Old thing")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("have Restore enabled in a writable workspace", async () => {
    seed();
    await renderApp("/trash");
    await expect.element(restoreButton("Website")).toBeEnabled();
  });
});
