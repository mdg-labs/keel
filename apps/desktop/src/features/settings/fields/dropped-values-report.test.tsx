import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import type { DroppedValue } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, refuse } from "@/test/mock-core";
// The popups of Base UI have no size rules without the stylesheet.
import "@/styles/globals.css";

type Shell = ReturnType<typeof installMockCore>;

function dropped(item: string, reason: DroppedValue["reason"]): DroppedValue {
  return { item, field: "f1", reason };
}

/**
 * A shell with two projects, the text field `f1` and four items: `i1` and `i2` in `p1`, `i3` in
 * `p2` and `i4`, a deleted one, in `p1`.
 */
function seed(): Shell {
  const shell = installMockCore();
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "OPS", "Operations"),
  );
  shell.state.items.push(
    node("i1", "task", "KEEL-1", "Fix the crash"),
    node("i2", "task", "KEEL-2", "Slow start"),
    node("i3", "task", "OPS-1", "Renew the certificate"),
    { ...node("i4", "task", "KEEL-3", "Old idea"), tombstone: { deleted_at: 0, deleted_by: "u" } },
  );
  shell.state.itemProjects.set("i3", "p2");
  shell.state.fields.push(field("f1", "Notes", "text"));
  return shell;
}

async function changeToNumber() {
  await page.getByRole("button", { name: "Change type…", exact: true }).click();
  await page.getByRole("combobox", { name: "New type", exact: true }).click();
  await page.getByRole("option", { name: "Number", exact: true }).click();
  await page.getByRole("button", { name: "Change type", exact: true }).click();
}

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

describe("the report of the values a type change cleared", () => {
  it("lists the cleared values grouped by reason, with the key and title of each item", async () => {
    const shell = seed();
    shell.state.droppedValues = [
      dropped("i1", "unparseable"),
      dropped("i2", "unparseable"),
      dropped("i3", "not_convertible"),
    ];
    await renderApp("/settings/fields/f1");
    await changeToNumber();

    await expect.element(page.getByText(/3 values were cleared/)).toBeInTheDocument();
    const unparseable = page.getByRole("region", {
      name: "The text does not read as a value of the new type",
    });
    await expect
      .element(unparseable.getByRole("heading", { level: 3 }))
      .toHaveTextContent("The text does not read as a value of the new type (2)");
    await expect.element(unparseable.getByRole("link", { name: "KEEL-1 Fix the crash" })).toBeInTheDocument();
    await expect.element(unparseable.getByRole("link", { name: "KEEL-2 Slow start" })).toBeInTheDocument();
    const convertible = page.getByRole("region", {
      name: "The new type has no counterpart for the value",
    });
    await expect
      .element(convertible.getByRole("link", { name: "OPS-1 Renew the certificate" }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_query:get_item").length).toBeGreaterThanOrEqual(3);
  });

  it("links each item to its detail panel, in its own project", async () => {
    const shell = seed();
    shell.state.droppedValues = [dropped("i1", "unparseable"), dropped("i3", "unparseable")];
    const { router } = await renderApp("/settings/fields/f1");
    await changeToNumber();

    const own = page.getByRole("link", { name: "KEEL-1 Fix the crash" });
    await expect.element(own).toHaveAttribute("href", "/projects/p1/list?item=i1");
    await expect
      .element(page.getByRole("link", { name: "OPS-1 Renew the certificate" }))
      .toHaveAttribute("href", "/projects/p2/list?item=i3");

    await own.click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toMatchObject({ item: "i1" });
    await expect.poll(() => shell.callsOf("core_query:get_item").length).toBeGreaterThan(2);
  });

  it("names a deleted item without a link, since its panel does not open", async () => {
    const shell = seed();
    shell.state.droppedValues = [dropped("i4", "unparseable")];
    await renderApp("/settings/fields/f1");
    await changeToNumber();

    const region = page.getByRole("region", { name: "Cleared values" });
    await expect.element(region.getByText(/KEEL-3/)).toBeInTheDocument();
    await expect.element(region.getByText(/\(deleted\)/)).toBeInTheDocument();
    expect(region.getByRole("link").elements()).toHaveLength(0);
  });

  it("still lists a value whose item could not be read, and reads it again on request", async () => {
    const shell = seed();
    shell.state.droppedValues = [dropped("i1", "unparseable")];
    shell.state.failNext.set(
      "core_query:get_item",
      refuse({ kind: "storage", message: "The disk is gone." }),
    );
    await renderApp("/settings/fields/f1");
    await changeToNumber();

    const region = page.getByRole("region", { name: "Cleared values" });
    await expect.element(region.getByText("Item i1")).toBeInTheDocument();
    await expect.element(region.getByRole("alert")).toHaveTextContent("could not be read: The disk is gone.");
    await expect.element(page.getByText(/1 value was cleared/)).toBeInTheDocument();

    await region.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(region.getByRole("link", { name: "KEEL-1 Fix the crash" })).toBeInTheDocument();
  });

  it("says when the item of a cleared value no longer exists", async () => {
    const shell = seed();
    shell.state.droppedValues = [dropped("gone", "unparseable")];
    await renderApp("/settings/fields/f1");
    await changeToNumber();

    await expect
      .element(page.getByRole("region", { name: "Cleared values" }).getByText("Item gone no longer exists"))
      .toBeInTheDocument();
  });

  it("shows the count at once and keeps a long list inside a scrolling region", async () => {
    const shell = seed();
    shell.state.droppedValues = Array.from({ length: 300 }, (_, index) => {
      const id = `bulk-${index}`;
      shell.state.items.push(node(id, "task", `KEEL-${100 + index}`, `Bulk item ${index}`));
      return dropped(id, "unparseable");
    });
    await renderApp("/settings/fields/f1");
    await changeToNumber();

    await expect.element(page.getByText(/300 values were cleared/)).toBeInTheDocument();
    const region = page.getByRole("region", { name: "Cleared values" });
    await expect
      .element(region.getByRole("link", { name: "KEEL-100 Bulk item 0" }))
      .toBeInTheDocument();
    const element = region.element() as HTMLElement;
    expect(element.scrollHeight).toBeGreaterThan(element.clientHeight);
    expect(element.clientHeight).toBeLessThanOrEqual(288);
  });
});
