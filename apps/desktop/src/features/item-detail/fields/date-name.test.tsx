// The accessible name of a custom date field's button, through the routes that show the fields.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, workflow } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";

/** The project `p1` with two date fields, of which the task `t1` holds a day for the first only. */
function seed(): void {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.fields.push(field("f1", "Announced on", "date"), field("f2", "Retired on", "date"));
  project.enabled_fields = ["f1", "f2"];
  const item = node("t1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  item.field_values = { f1: { type: "date", value: "2026-07-01" } };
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

describe("the name of a custom date field's button", () => {
  it.each([
    ["the panel", "/projects/p1/list?item=t1"],
    ["the item page", "/projects/p1/items/t1"],
  ])("holds the day it shows, and the field's name alone without one, in %s", async (_, path) => {
    seed();
    await renderApp(path);
    await expect
      .element(page.getByRole("button", { name: "Announced on: Jul 1, 2026", exact: true }))
      .toHaveTextContent("Jul 1, 2026");
    await expect
      .element(page.getByRole("button", { name: "Retired on", exact: true }))
      .toHaveTextContent("None");
  });
});
