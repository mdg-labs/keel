// A toast's title is never cut (design guide 6.7), whatever it names.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { ToastProvider, toastManager } from "@/components/ui/toast";
import { execute } from "@/lib/core";
import { installMockCore, node, workflow } from "@/test/mock-core";

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
});

/** A project key is at most ten characters; a field name has no limit. */
const KEY = "WWWWWWWWWW-1000000";
const FIELD = "Customer acceptance criteria agreed with the steering committee before the release";
const FILE = `${"meeting_minutes_".repeat(12)}final.pdf`;

const TITLES = [
  "It is not known whether the change was made",
  "It is not known whether the change was undone",
  "It is not known whether the change was redone",
  "It is not known whether the tasks were created",
  "The change was made, but saving it failed",
  `It is not known whether the description of ${KEY} was saved`,
  `The description of ${KEY} was not saved`,
  `It is not known whether the change to the ${FIELD} of ${KEY} was saved`,
  `The change to the ${FIELD} of ${KEY} was not saved`,
  `It is not known whether ${FILE} was attached`,
  `Could not attach ${FILE}`,
];

/** The parts of the toast with this title, once it has come to rest. */
async function toastTitled(title: string) {
  await expect.element(page.getByText(title, { exact: true })).toBeVisible();
  const heading = page.getByText(title, { exact: true }).element() as HTMLElement;
  const root = heading.closest<HTMLElement>("[role=dialog], [role=alertdialog]");
  if (!root) throw new Error("no toast");
  await expect.poll(() => root.getAnimations({ subtree: true }).length).toBe(0);
  return { heading, root };
}

function expectInside(inner: DOMRect, outer: DOMRect) {
  expect(inner.width).toBeGreaterThan(0);
  expect(inner.left).toBeGreaterThanOrEqual(outer.left);
  expect(inner.right).toBeLessThanOrEqual(outer.right);
  expect(inner.top).toBeGreaterThanOrEqual(outer.top);
  expect(inner.bottom).toBeLessThanOrEqual(outer.bottom);
}

const windowRect = () => new DOMRect(0, 0, window.innerWidth, window.innerHeight);

describe("the title of a toast", () => {
  it.each(TITLES)("shows in full, with the action inside the toast: %s", async (title) => {
    await render(<ToastProvider />);
    toastManager.add({
      type: "error",
      title,
      description: "storage: it is not known whether the command was written",
      timeout: 0,
      actionProps: { children: "Copy text" },
    });
    const { heading, root } = await toastTitled(title);

    // The width a toast has in a window wide enough for it.
    expect(root.getBoundingClientRect().width).toBe(400);
    expect(heading.scrollWidth).toBeLessThanOrEqual(heading.clientWidth);
    expect(heading.scrollHeight).toBeLessThanOrEqual(heading.clientHeight);
    expectInside(heading.getBoundingClientRect(), root.getBoundingClientRect());
    expectInside(root.querySelector("[data-slot=toast-action]")!.getBoundingClientRect(), root.getBoundingClientRect());
    expectInside(root.getBoundingClientRect(), windowRect());
  });

  it("scrolls when it is longer than the window has room for, and keeps the action in view", async () => {
    await render(<ToastProvider />);
    const title = `It is not known whether the change to the ${`${FIELD} `.repeat(40)}of ${KEY} was saved`;
    toastManager.add({
      type: "error",
      title,
      description: "storage: it is not known whether the command was written",
      timeout: 0,
      actionProps: { children: "Copy text" },
    });
    const { heading, root } = await toastTitled(title);

    expect(heading.scrollWidth).toBeLessThanOrEqual(heading.clientWidth);
    expect(heading.scrollHeight).toBeGreaterThan(heading.clientHeight);
    expect(getComputedStyle(heading).overflowY).toBe("auto");
    expectInside(root.querySelector("[data-slot=toast-action]")!.getBoundingClientRect(), root.getBoundingClientRect());
    expectInside(root.getBoundingClientRect(), windowRect());
  });

  it("shows the item key of the description's toast without a hover", async () => {
    await render(<ToastProvider />);
    const title = "It is not known whether the description of KEEL-12 was saved";
    toastManager.add({ type: "error", title, timeout: 0, actionProps: { children: "Copy text" } });
    const { heading, root } = await toastTitled(title);

    const text = heading.firstChild as Text;
    const range = document.createRange();
    range.setStart(text, title.indexOf("KEEL-12"));
    range.setEnd(text, title.indexOf("KEEL-12") + "KEEL-12".length);
    expectInside(range.getBoundingClientRect(), heading.getBoundingClientRect());
    expectInside(range.getBoundingClientRect(), root.getBoundingClientRect());
  });

  it("shows in full for a write of the app whose outcome is not known", async () => {
    const shell = installMockCore();
    const project = node("p1", "project", "KEEL", "Keel");
    project.workflow = "w1";
    shell.state.projects.push(project);
    shell.state.workflows.push(workflow("w1", [{ id: "s1", name: "To do", category: "todo", color: "#6b7280" }]));
    shell.state.items.push(node("i1", "task", "KEEL-1", "Write the docs"));
    shell.state.writeFails.set("core_execute:update_item", "unknown");
    await render(<ToastProvider />);

    await expect(execute({ type: "update_item", id: "i1", title: "Renamed" })).rejects.toThrow("not known");

    const { heading } = await toastTitled("It is not known whether the change was made");
    expect(heading.scrollWidth).toBeLessThanOrEqual(heading.clientWidth);
    expect(heading.scrollHeight).toBeLessThanOrEqual(heading.clientHeight);
  });
});
