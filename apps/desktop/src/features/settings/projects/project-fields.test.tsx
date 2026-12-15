import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, refuse } from "@/test/mock-core";
// The popups of Base UI have no size rules without the stylesheet.
import "@/styles/globals.css";

type Shell = ReturnType<typeof installMockCore>;

/**
 * A shell with the project `p1`, which has the field `f1` enabled, two more live fields (`f2`
 * required, `f3`) and a deleted one (`f4`).
 */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const project = node("p1", "project", "KEEL", "Keel");
  project.enabled_fields = ["f1"];
  shell.state.projects.push(project);
  const required = field("f2", "Estimate", "number");
  required.required = true;
  const deleted = field("f4", "Customer", "text");
  deleted.tombstone = { deleted_at: 0, deleted_by: "u" };
  shell.state.fields.push(
    field("f1", "Severity", "single_select", ["Low", "High"]),
    required,
    field("f3", "Link", "url"),
    deleted,
  );
  return shell;
}

/** The command of the last `core_execute` of `type`. */
function lastCommand(shell: Shell, type: string): unknown {
  const call = shell.callsOf(`core_execute:${type}`).at(-1);
  return (call?.payload as { command: unknown } | undefined)?.command;
}

const toggle = (name: string) => page.getByRole("switch", { name: `Enable ${name}`, exact: true });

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

describe("the Fields section of the project settings", () => {
  it("lists the live fields with a switch for each, on for the enabled ones, and no deleted field", async () => {
    seed();
    await renderApp("/projects/p1/settings");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Settings", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Keel", exact: true }))
      .toHaveAttribute("href", "/projects/p1/list");
    expect(document.querySelectorAll("h1")).toHaveLength(1);
    expect(document.querySelector("table")).toBeNull();
    await expect.element(toggle("Severity")).toBeChecked();
    await expect.element(toggle("Estimate")).not.toBeChecked();
    await expect.element(toggle("Link")).not.toBeChecked();
    await expect.element(page.getByText("Required", { exact: true })).toBeInTheDocument();
    expect(page.getByText("Customer", { exact: true }).elements()).toHaveLength(0);
    expect(page.getByRole("switch", { name: "Enable Customer", exact: true }).elements()).toHaveLength(0);
  });

  it("shows the note that disabling a field keeps the values", async () => {
    seed();
    await renderApp("/projects/p1/settings");
    await expect
      .element(
        page.getByText(
          "A field is offered on the items of this project while it is enabled. Disabling a field keeps the values the items hold; they show again when it is enabled again.",
          { exact: true },
        ),
      )
      .toBeInTheDocument();
  });

  it("enables a field for the project", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await toggle("Estimate").click();

    await expect.element(toggle("Estimate")).toBeChecked();
    expect(lastCommand(shell, "enable_field_for_project")).toEqual({
      type: "enable_field_for_project",
      field: "f2",
      project: "p1",
    });
    expect(shell.state.projects[0]?.enabled_fields).toEqual(["f1", "f2"]);
  });

  it("disables a field for the project", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await toggle("Severity").click();

    await expect.element(toggle("Severity")).not.toBeChecked();
    expect(lastCommand(shell, "disable_field_for_project")).toEqual({
      type: "disable_field_for_project",
      field: "f1",
      project: "p1",
    });
    expect(shell.state.projects[0]?.enabled_fields).toEqual([]);
  });

  it("shows the core's refusal under the switch that caused it and leaves the switch as it was", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:enable_field_for_project",
      refuse({ kind: "validation", message: "field f3 is deleted" }),
    );
    await renderApp("/projects/p1/settings");
    await toggle("Link").click();

    await expect.element(page.getByText("field f3 is deleted", { exact: true })).toBeInTheDocument();
    await expect.element(toggle("Link")).not.toBeChecked();
  });

  it("shows a skeleton while the fields load", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/settings");
    await expect.element(page.getByRole("status", { name: "Loading the fields" })).toBeInTheDocument();
    release();
    await expect.element(toggle("Severity")).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading the fields" }).elements()).toHaveLength(0);
  });

  it("says when the workspace has no custom field, with the way to create one", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    const { router } = await renderApp("/projects/p1/settings");
    await expect.element(page.getByText("No custom fields yet", { exact: true })).toBeInTheDocument();
    await page.getByRole("link", { name: "Create a field", exact: true }).click();
    expect(router.state.location.pathname).toBe("/settings/fields");
  });

  it("shows the error with a retry, never an empty section", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/settings");
    await expect
      .element(page.getByText("The fields could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("No custom fields yet", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(toggle("Severity")).toBeInTheDocument();
  });

  it("says when the project does not exist", async () => {
    seed();
    await renderApp("/projects/nope/settings");
    await expect.element(page.getByText("Project not found", { exact: true })).toBeInTheDocument();
  });

  it("shows the error with a retry when the projects cannot be read", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/settings");
    await expect
      .element(page.getByText("The project could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Project not found", { exact: true }).elements()).toHaveLength(0);
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(toggle("Severity")).toBeInTheDocument();
  });
});

describe("the Fields section of the project settings in a read-only workspace", () => {
  it("shows the switches in their state and disables every one", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/projects/p1/settings");
    await expect.element(toggle("Severity")).toBeChecked();
    for (const name of ["Severity", "Estimate", "Link"]) {
      await expect.element(toggle(name)).toBeDisabled();
    }
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

