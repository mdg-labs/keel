import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { LazyGanttView } from "./lazy-gantt";

afterEach(async () => {
  await cleanup();
  vi.restoreAllMocks();
});

const props = { projectId: "p1", scale: "week", onOpenItem: () => {} } as const;
const Chart = () => <p>the chart</p>;

describe("the lazy Gantt view", () => {
  it("shows the view once its chunk is loaded", async () => {
    const load = vi.fn(async () => ({ default: Chart }));
    await render(<LazyGanttView {...props} load={load} />);
    await expect.element(page.getByText("the chart")).toBeInTheDocument();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("says that the chunk could not be loaded, with the reason, and asks for it again on retry", async () => {
    const load = vi
      .fn()
      .mockRejectedValueOnce(new Error("Failed to fetch dynamically imported module"))
      .mockResolvedValue({ default: Chart });
    vi.spyOn(console, "error").mockImplementation(() => {});
    await render(<LazyGanttView {...props} load={load} />);
    await expect.element(page.getByText("The timeline could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Failed to fetch dynamically imported module")).toBeInTheDocument();
    expect(page.getByText("the chart").elements()).toEqual([]);

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("the chart")).toBeInTheDocument();
    expect(page.getByText("The timeline could not be loaded").elements()).toEqual([]);
    expect(load).toHaveBeenCalledTimes(2);
  });
});
