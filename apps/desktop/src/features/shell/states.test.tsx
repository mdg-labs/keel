// The states are laid out by the stylesheet: the view size is centred in its container.
import "@/styles/globals.css";
import { InboxIcon } from "lucide-react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, EmptyState, ErrorState, SKELETON_DELAY_MS } from "./states";

afterEach(async () => {
  await cleanup();
  vi.useRealTimers();
});

function box(element: Element) {
  const rect = element.getBoundingClientRect();
  return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
}

describe("ErrorState", () => {
  it.each(["view", "compact"] as const)(
    "shows an icon, what failed, the core's message and a retry that asks again, in the %s size",
    async (size) => {
      const onRetry = vi.fn();
      await render(
        <ErrorState
          error={{ message: "the index is rebuilding" }}
          onRetry={onRetry}
          size={size}
          title="The fields could not be loaded"
        />,
      );
      const alert = page.getByRole("alert");
      await expect.element(alert).toHaveAttribute("data-size", size);
      await expect
        .element(alert.getByText("The fields could not be loaded", { exact: true }))
        .toBeInTheDocument();
      await expect
        .element(alert.getByText("the index is rebuilding", { exact: true }))
        .toBeInTheDocument();
      expect(alert.element().querySelector("svg[aria-hidden=true]")).not.toBeNull();
      await alert.getByRole("button", { name: "Try again", exact: true }).click();
      expect(onRetry).toHaveBeenCalledTimes(1);
    },
  );

  it("is not an alert box, and offers no retry when the caller gave none", async () => {
    await render(<ErrorState error={{ message: "it broke" }} title="Nothing loaded" />);
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    expect(alert.element().getAttribute("data-slot")).toBe("error-state");
    expect(document.querySelector("[data-slot=alert]")).toBeNull();
    await expect
      .element(page.getByRole("button", { name: "Try again", exact: true }))
      .not.toBeInTheDocument();
  });

  it("is compact unless it stands for a whole view", async () => {
    await render(<ErrorState error={{ message: "it broke" }} title="Nothing loaded" />);
    await expect.element(page.getByRole("alert")).toHaveAttribute("data-size", "compact");
  });

  it("centres the view size in its container", async () => {
    await render(
      <div className="flex flex-col" style={{ height: 480, width: 640 }}>
        <ErrorState error={{ message: "it broke" }} size="view" title="Nothing loaded" />
      </div>,
    );
    const alert = page.getByRole("alert").element();
    const container = alert.parentElement as HTMLElement;
    const inside = box(alert);
    const around = box(container);
    expect(Math.abs(inside.x - around.x)).toBeLessThan(2);
    expect(Math.abs(inside.y - around.y)).toBeLessThan(2);
    expect(alert.getBoundingClientRect().height).toBeGreaterThan(400);
  });

  it("keeps the compact size in one row with its action", async () => {
    await render(
      <div style={{ width: 640 }}>
        <ErrorState error={{ message: "it broke" }} onRetry={() => {}} title="Nothing loaded" />
      </div>,
    );
    const alert = page.getByRole("alert").element();
    const button = alert.querySelector("button") as HTMLElement;
    const text = alert.querySelector("p") as HTMLElement;
    expect(Math.abs(box(button).y - box(text).y)).toBeLessThan(4);
  });
});

describe("EmptyState", () => {
  it.each(["view", "compact"] as const)(
    "shows an icon, a title, a description and an action in the %s size",
    async (size) => {
      await render(
        <EmptyState
          action={<button type="button">Add one</button>}
          description="Add one to get started."
          icon={InboxIcon}
          size={size}
          title="Nothing here yet"
        />,
      );
      const state = document.querySelector("[data-slot=empty-state]") as HTMLElement;
      expect(state.getAttribute("data-size")).toBe(size);
      expect(state.querySelector("[data-slot=empty-media] svg")).not.toBeNull();
      await expect.element(page.getByText("Nothing here yet", { exact: true })).toBeInTheDocument();
      await expect
        .element(page.getByText("Add one to get started.", { exact: true }))
        .toBeInTheDocument();
      await expect
        .element(page.getByRole("button", { name: "Add one", exact: true }))
        .toBeInTheDocument();
    },
  );

  it("leaves out the description and the action when there are none", async () => {
    await render(<EmptyState icon={InboxIcon} title="Nothing here yet" />);
    expect(document.querySelector("[data-slot=empty-description]")).toBeNull();
    expect(document.querySelector("[data-slot=empty-content]")).toBeNull();
    await expect.element(page.getByText("Nothing here yet", { exact: true })).toBeInTheDocument();
  });

  it("is larger in the view size than in the compact size", async () => {
    await render(
      <div>
        <div data-testid="view">
          <EmptyState icon={InboxIcon} size="view" title="Nothing here yet" />
        </div>
        <div data-testid="compact">
          <EmptyState icon={InboxIcon} size="compact" title="Nothing here yet" />
        </div>
      </div>,
    );
    const height = (id: string) =>
      document.querySelector(`[data-testid=${id}]`)?.getBoundingClientRect().height ?? 0;
    expect(height("view")).toBeGreaterThan(height("compact"));
  });
});

describe("Delayed", () => {
  it("shows nothing for the first 200 ms and its children afterwards", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    expect(SKELETON_DELAY_MS).toBe(200);
    await render(
      <Delayed>
        <Skeleton aria-label="Loading rows" role="status" />
      </Delayed>,
    );
    const skeleton = page.getByRole("status", { name: "Loading rows", exact: true });
    await vi.advanceTimersByTimeAsync(SKELETON_DELAY_MS - 1);
    await expect.element(skeleton).not.toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(1);
    await expect.element(skeleton).toBeInTheDocument();
  });

  it("shows nothing at all when the content arrives before the delay", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const wait = (ready: boolean) =>
      ready ? (
        <p>The rows</p>
      ) : (
        <Delayed>
          <Skeleton aria-label="Loading rows" role="status" />
        </Delayed>
      );
    const view = await render(wait(false));
    await vi.advanceTimersByTimeAsync(SKELETON_DELAY_MS - 50);
    await view.rerender(wait(true));
    await expect.element(page.getByText("The rows", { exact: true })).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(SKELETON_DELAY_MS * 5);
    await expect
      .element(page.getByRole("status", { name: "Loading rows", exact: true }))
      .not.toBeInTheDocument();
    expect(vi.getTimerCount()).toBe(0);
  });
});
