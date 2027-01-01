// The label column of a property row, measured in the whole app: the stylesheet gives the label its
// width and the rail its own.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, workflow } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";

/** One word of 30 characters, which is wider than the label column. */
const LONG_WORD = "Projektverantwortlichennummern";
const NAMES = [
  LONG_WORD,
  "Datenschutzfolgenabschätzung Verantwortlichkeitsmatrix",
  "Date of the next review",
  "Owner",
];

/** The project `p1` with a text field of each of `NAMES`, and the task `t1`. */
function seed(): void {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  const fields = NAMES.map((name, at) => field(`f${at}`, name, "text"));
  shell.state.fields.push(...fields);
  project.enabled_fields = fields.map((definition) => definition.id);
  const item = node("t1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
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

const slot = (name: string) => document.querySelector<HTMLElement>(`[data-slot=${name}]`);
const LINE_HEIGHT = 16;

/**
 * The row of the `at`th field inside `within`, as it is drawn: the box of the label's column, the box
 * the label's text takes, which can reach past its column, and the box of the value.
 */
function measure(within: HTMLElement, at: number) {
  const row = within.querySelector(`[data-field=f${at}]`)!;
  const label = row.querySelector("dt")!;
  const text = document.createRange();
  text.selectNodeContents(label);
  return {
    column: label.getBoundingClientRect(),
    text: text.getBoundingClientRect(),
    value: row.querySelector("dd")!.getBoundingClientRect(),
  };
}

function expectLabelsBeforeValues(within: HTMLElement): void {
  NAMES.forEach((name, at) => {
    const { column, text, value } = measure(within, at);
    expect(column.right, name).toBeLessThan(value.left);
    expect(text.right, name).toBeLessThanOrEqual(column.right);
  });
  // The long word is broken onto further lines rather than cut; a short name stays on one.
  expect(measure(within, 0).text.height).toBeGreaterThan(LINE_HEIGHT);
  expect(measure(within, NAMES.indexOf("Owner")).text.height).toBeLessThanOrEqual(LINE_HEIGHT);
}

describe("a field name wider than the label column", () => {
  it("ends before its value in the panel's Fields rows", async () => {
    seed();
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(page.getByRole("textbox", { name: LONG_WORD, exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("term").filter({ hasText: LONG_WORD })).toHaveTextContent(LONG_WORD);

    const panel = slot("drawer-popup")!;
    // The panel slides in; its rows are measured where they come to rest.
    await expect.poll(() => panel.getAnimations().length).toBe(0);
    expectLabelsBeforeValues(panel);
  });

  it("ends before its value in the item page's rail", async () => {
    seed();
    await renderApp("/projects/p1/items/t1");
    await expect.element(page.getByRole("textbox", { name: LONG_WORD, exact: true })).toBeInTheDocument();

    const rail = slot("item-page-rail")!;
    expect(rail.getBoundingClientRect().width).toBe(256);
    expectLabelsBeforeValues(rail);
  });
});
