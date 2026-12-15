// The parent list is a popover placed by the stylesheet; without it the options can sit off screen.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { openPanel, REFUSALS, seed } from "./test-harness";

const parent = () => page.getByRole("combobox", { name: "Parent", exact: true });

async function choose(option: string) {
  await parent().click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("the parent control", () => {
  it("shows the parent of the item", async () => {
    seed();
    await openPanel("t1");
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
  });

  it("sits under a Parent section header like Description and Sub-items", async () => {
    seed();
    await openPanel("t1");
    const header = page.getByRole("heading", { name: "Parent", exact: true });
    await expect.element(header).toBeInTheDocument();
    const section = header.element().closest("[data-slot=panel-section]");
    expect(section?.contains(parent().element())).toBe(true);
    expect([...document.querySelectorAll("p")].some((line) => line.textContent === "Parent")).toBe(false);
  });

  it("moves the item to the end of the parent that was chosen", async () => {
    const core = seed();
    await openPanel("t1");
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
    await choose("KEEL-2 Other epic");
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "e2", place: { type: "last" } },
    ]);
    await expect.element(parent()).toHaveValue("KEEL-2 Other epic");
    expect(core.state.parents.get("t1")).toBe("e2");
  });

  it("moves a task to the project", async () => {
    const core = seed();
    await openPanel("t1");
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
    await choose("KEEL Keel");
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "p1", place: { type: "last" } },
    ]);
    await expect.element(parent()).toHaveValue("KEEL Keel");
  });

  it("sends nothing when the parent it already has is chosen", async () => {
    const core = seed();
    await openPanel("t1");
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
    await choose("KEEL-1 Docs epic");
    expect(core.commandsOf("move_item")).toEqual([]);
  });

  for (const [name, refusal] of Object.entries(REFUSALS)) {
    it(`shows the refusal ${name} at the control and keeps the parent that was shown`, async () => {
      const core = seed();
      core.state.refuseNext.set("move_item", refusal);
      await openPanel("t1");
      await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
      await choose("KEEL-2 Other epic");
      await expect.element(page.getByRole("alert")).toHaveTextContent(refusal.message);
      await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
      await expect.element(parent()).toHaveAttribute("aria-invalid", "true");
      expect(core.state.parents.get("t1")).toBe("e1");
    });
  }

  it("moves the item on a retry after a refusal and clears the message", async () => {
    const core = seed();
    core.state.refuseNext.set("move_item", REFUSALS.parentKind);
    await openPanel("t1");
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
    await choose("KEEL-2 Other epic");
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    await choose("KEEL-2 Other epic");
    await expect.element(parent()).toHaveValue("KEEL-2 Other epic");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(core.commandsOf("move_item")).toHaveLength(2);
  });
});

describe("the parent control in a read-only workspace", () => {
  it("is disabled and keeps the parent readable", async () => {
    const core = seed();
    await openPanel("t1", () => {}, { readOnly: true });
    await expect.element(parent()).toHaveValue("KEEL-1 Docs epic");
    await expect.element(parent()).toBeDisabled();
    expect(core.commandsOf("move_item")).toEqual([]);
  });

  it("stays enabled in a writable workspace", async () => {
    seed();
    await openPanel("t1");
    await expect.element(parent()).toBeEnabled();
  });
});
