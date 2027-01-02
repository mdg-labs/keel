// The accessible names of required custom field inputs, through the dialog `c` opens on a project.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, workflow } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";

/** The project `p1` with the required field `definition`, and its New item dialog opened with `c`. */
async function openDialog(definition: FieldDef_Serialize): Promise<void> {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  project.enabled_fields = [definition.id];
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.fields.push({ ...definition, required: true });
  await renderApp("/projects/p1/list");
  await expect.element(page.getByRole("button", { name: "New item" }).first()).toBeInTheDocument();
  await userEvent.keyboard("c");
}

beforeEach(async () => {
  await setViewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  window.localStorage.clear();
});

describe("the name of a required date field's button in the New item dialog", () => {
  it("holds the day it shows, and the field's name alone without one", async () => {
    // The calendar opens on the current month: pin the day so the test does not depend on it.
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 5, 10, 12));
    await openDialog(field("f1", "Announced on", "date"));
    const empty = page.getByRole("button", { name: "Announced on", exact: true });
    await expect.element(empty).toHaveTextContent("No date");
    await empty.click();
    await page.getByRole("button", { name: /June 15th, 2026/ }).click();
    await expect
      .element(page.getByRole("button", { name: "Announced on: Jun 15, 2026", exact: true }))
      .toHaveTextContent("Jun 15, 2026");
  });
});

describe("the names of a required multi select field's boxes in the New item dialog", () => {
  it("are the options' names, in a group named after the field", async () => {
    await openDialog(field("f1", "Parts", "multi_select", ["Core", "Shell"]));
    const group = page.getByRole("group", { name: "Parts", exact: true });
    const core = group.getByRole("checkbox", { name: "Core", exact: true });
    await expect.element(group.getByRole("checkbox", { name: "Shell", exact: true })).not.toBeChecked();
    await core.click();
    await expect.element(core).toBeChecked();
  });
});
