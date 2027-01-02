// What is announced for a custom checkbox field's box, through the routes that show the fields.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, workflow } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";

/** The project `p1` with three checkbox fields, of which the task `t1` holds yes, no and nothing. */
function seed(): void {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.fields.push(
    field("f1", "Billable", "checkbox"),
    field("f2", "Blocked", "checkbox"),
    field("f3", "Reviewed", "checkbox"),
  );
  project.enabled_fields = ["f1", "f2", "f3"];
  const item = node("t1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  item.field_values = {
    f1: { type: "checkbox", value: true },
    f2: { type: "checkbox", value: false },
  };
  shell.state.items.push(item);
  shell.state.itemProjects.set("t1", "p1");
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
  window.localStorage.clear();
});

describe("what is announced for a custom checkbox field's box", () => {
  const box = (name: string) => page.getByRole("checkbox", { name, exact: true });

  it.each([
    ["the panel", "/projects/p1/list?item=t1"],
    ["the item page", "/projects/p1/items/t1"],
  ])("tells yes, no and no value apart in %s", async (_, path) => {
    seed();
    await renderApp(path);
    await expect.element(box("Billable")).toBeChecked();
    await expect.element(box("Billable")).toHaveAccessibleDescription("");
    await expect.element(box("Blocked")).not.toBeChecked();
    await expect.element(box("Blocked")).toHaveAccessibleDescription("");
    await expect.element(box("Reviewed")).not.toBeChecked();
    await expect.element(box("Reviewed")).toHaveAccessibleDescription("None");
  });

});
