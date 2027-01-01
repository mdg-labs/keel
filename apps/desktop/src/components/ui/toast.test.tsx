import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { ToastProvider, toastManager } from "@/components/ui/toast";

afterEach(async () => {
  toastManager.close();
  await cleanup();
});

function toastOf(title: string): HTMLElement {
  const root = page.getByText(title, { exact: true }).element().closest("[data-slot=toast-title]")?.parentElement
    ?.parentElement?.parentElement;
  if (!(root instanceof HTMLElement)) throw new Error("no toast");
  return root;
}

describe("ToastProvider", () => {
  it.each([
    ["error", "text-destructive-foreground"],
    ["warning", "text-warning"],
    ["success", "text-success"],
    ["info", "text-info"],
    [undefined, "text-info"],
  ] as const)("shows a 14 px icon for the kind %s", async (type, colourClass) => {
    await render(<ToastProvider />);
    toastManager.add({ type, title: "Something happened" });
    await expect.element(page.getByText("Something happened", { exact: true })).toBeVisible();

    const icon = toastOf("Something happened").querySelector("[data-slot=toast-icon] svg") as SVGElement;
    expect(icon).not.toBeNull();
    expect(Math.round(icon.getBoundingClientRect().width)).toBe(14);
    const probe = document.createElement("span");
    probe.className = colourClass;
    document.body.append(probe);
    expect(getComputedStyle(icon).color).toBe(getComputedStyle(probe).color);
    probe.remove();
  });

  it("wraps the title and keeps the reason to one line, with at most one action", async () => {
    await render(<ToastProvider />);
    const title = "The description of KEEL-1234 was not saved and this title is long enough to need more room";
    const reason = "The workspace could not be written because the folder is full and the disk refused the change";
    toastManager.add({
      type: "error",
      title,
      description: reason,
      actionProps: { children: "Copy text" },
    });
    await expect.element(page.getByText(title, { exact: true })).toBeVisible();

    const root = toastOf(title);
    const titleBox = root.querySelector("[data-slot=toast-title]") as HTMLElement;
    const reasonBox = root.querySelector("[data-slot=toast-description]") as HTMLElement;
    const titleHeight = Math.round(titleBox.getBoundingClientRect().height);
    expect(titleHeight).toBeGreaterThan(20);
    expect(titleHeight % 20).toBe(0);
    expect(Math.round(reasonBox.getBoundingClientRect().height)).toBe(16);
    expect(getComputedStyle(reasonBox).fontSize).toBe("12px");
    expect(root.querySelectorAll("[data-slot=toast-action]")).toHaveLength(1);
    expect(root.querySelectorAll("button")).toHaveLength(1);
    expect(getComputedStyle(root).borderTopLeftRadius).toBe("10px");
  });
});
