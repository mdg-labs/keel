import { clearMocks } from "@tauri-apps/api/mocks";
import { Gantt } from "dhtmlx-gantt";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { CoreProvider } from "@/lib/core-provider";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { renderWithCore } from "@/test/render-core";
import { setViewport } from "@/test/viewport";
import GanttView from "./gantt-view";
import { addItem, barIds, barOf, chartState, DOING, DONE, NOW, resetKeys, rowIds, rowOf, seed, seedOutline } from "./test-support";

/** Whatever DHTMLX puts in the document, by the class names it gives it. */
const DHTMLX_NODES = '[class*="gantt_"], [class*="gantt-"], [class*="dhx"]';

/** The computed colour a CSS colour expression resolves to, read off a probe so that colour spaces compare equal. */
function colorOf(expression: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = expression;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

beforeEach(async () => {
  resetKeys();
  await page.viewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.documentElement.classList.remove("dark");
  window.localStorage.clear();
});

/** The chart in a pane of the height the page gives it. */
function Pane() {
  return (
    <div className="flex h-150 flex-col">
      <GanttView onOpenItem={() => {}} projectId="p1" scale="week" />
    </div>
  );
}

describe("mounting the chart", () => {
  it("makes an instance for each mount and destroys it on unmount, leaving no DHTMLX node in the document", async () => {
    const shell = seed();
    seedOutline(shell);
    const made = vi.spyOn(Gantt, "getGanttInstance");
    for (let cycle = 1; cycle <= 10; cycle += 1) {
      const screen = await renderWithCore(<Pane />);
      await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
      // A tooltip is a node DHTMLX adds to the document outside its container.
      await userEvent.hover(barOf("e1") as HTMLElement);
      await vi.waitFor(() => expect(document.querySelector(".gantt_tooltip")).not.toBeNull());
      expect(made).toHaveBeenCalledTimes(cycle);
      const destroy = vi.spyOn(made.mock.results[cycle - 1]?.value, "destructor");
      await screen.unmount();
      expect(destroy).toHaveBeenCalledTimes(1);
      expect(document.querySelector(DHTMLX_NODES)).toBeNull();
    }
    expect(document.querySelector(".keel-gantt")).toBeNull();
  });

  it("draws nothing for a chart that unmounts before its items are read", async () => {
    const shell = seed();
    seedOutline(shell);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const made = vi.spyOn(Gantt, "getGanttInstance");
    const screen = await renderWithCore(<Pane />);
    await screen.unmount();
    release();
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(made).not.toHaveBeenCalled();
    expect(document.querySelector(DHTMLX_NODES)).toBeNull();
  });

  it("fetches nothing from the network, and does not use the font DHTMLX declares", async () => {
    const shell = seed();
    seedOutline(shell);
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    await userEvent.hover(barOf("e1") as HTMLElement);
    await vi.waitFor(() => expect(document.querySelector(".gantt_tooltip")).not.toBeNull());

    const foreign = performance
      .getEntriesByType("resource")
      .map((entry) => entry.name)
      .filter((name) => !name.startsWith(location.origin) && !name.startsWith("data:") && !name.startsWith("blob:"));
    expect(foreign).toEqual([]);

    const declared = [...document.styleSheets]
      .flatMap((sheet) => [...sheet.cssRules])
      .filter((rule): rule is CSSFontFaceRule => rule instanceof CSSFontFaceRule)
      .filter((rule) => rule.style.getPropertyValue("src").includes("fonts.gstatic.com"));
    // The declaration is there, so that "nothing was fetched" says something: no element uses it.
    expect(declared.length).toBeGreaterThan(0);
    const started = [...document.fonts].filter(
      (face) => face.family.replaceAll('"', "") === "Inter" && face.status !== "unloaded",
    );
    expect(started).toEqual([]);
    const chart = document.querySelector(".keel-gantt") as HTMLElement;
    const families = new Set(
      [chart, ...chart.querySelectorAll<HTMLElement>("*")].map((element) => getComputedStyle(element).fontFamily),
    );
    expect([...families].filter((family) => /(^|,\s*)"?Inter"?(,|$)/.test(family))).toEqual([]);
  });
});

describe("the theme", () => {
  const COLOURS: readonly [string, string][] = [
    ["base-colors-background", "background"],
    ["base-colors-background-alt", "muted"],
    ["base-colors-text-base", "foreground"],
    ["base-colors-text-light", "muted-foreground"],
    ["base-colors-text-on-fill", "primary-foreground"],
    ["base-colors-border", "border"],
    ["base-colors-border-light", "border"],
    ["base-colors-select", "accent"],
    ["base-colors-hover-color", "accent"],
    ["base-colors-icons", "muted-foreground"],
    ["base-colors-neutral", "muted-foreground"],
    ["base-colors-primary", "primary"],
    ["base-colors-error", "destructive"],
    ["task-background", "primary"],
    ["task-color", "primary-foreground"],
    ["link-background", "muted-foreground"],
    ["link-background-hover", "foreground"],
  ];

  it("maps Keel's tokens onto the variables of docs/design.md section 6.12, in light and dark", async () => {
    const shell = seed();
    seedOutline(shell);
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const compare = () =>
      COLOURS.filter(([variable, token]) => colorOf(`var(--dhx-gantt-${variable})`) !== colorOf(`var(--${token})`)).map(
        ([variable]) => variable,
      );
    expect(compare()).toEqual([]);
    const light = colorOf("var(--dhx-gantt-base-colors-background)");
    document.documentElement.classList.add("dark");
    expect(compare()).toEqual([]);
    expect(colorOf("var(--dhx-gantt-base-colors-background)")).not.toBe(light);

    const probe = document.createElement("div");
    probe.style.cssText = "border-radius: var(--dhx-gantt-border-radius); font-family: var(--dhx-gantt-font-family)";
    document.body.append(probe);
    expect(getComputedStyle(probe).borderTopLeftRadius).toBe("6px");
    expect(getComputedStyle(probe).fontFamily).toBe(getComputedStyle(document.body).fontFamily);
    probe.remove();
  });

  it("restyles the chart when .dark is set, without drawing it again", async () => {
    const shell = seed();
    seedOutline(shell);
    // The chart is drawn once the order of the children has been read, however long that takes:
    // the read is held back until it is clear that nothing is drawn before it.
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_children",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_children")).not.toHaveLength(0));
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(document.querySelector(".gantt_container")).toBeNull();
    release();
    await vi.waitFor(() => expect(barIds()).toHaveLength(5));
    // The chart lays itself out and scrolls to its first date after it is drawn: wait until nothing of it moves
    // any more. What it draws is final by then, as it was not drawn before the read of the order was answered.
    let last = "";
    await vi.waitFor(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const now = chartState();
      const was = last;
      last = now;
      expect(now).toBe(was);
    });
    const container = document.querySelector(".gantt_container") as HTMLElement;
    const row = document.querySelector(".gantt_grid_data .gantt_row") as HTMLElement;
    const bars = { todo: barOf("t2"), in_progress: barOf("t1"), done: barOf("s1") };
    const mutated = vi.fn();
    const watcher = new MutationObserver(mutated);
    watcher.observe(container, { childList: true, subtree: true });

    const draw = () => ({
      background: getComputedStyle(container).backgroundColor,
      text: getComputedStyle(row.querySelector(".keel-title") as HTMLElement).color,
      todo: getComputedStyle(bars.todo as HTMLElement).backgroundColor,
      in_progress: getComputedStyle(bars.in_progress as HTMLElement).backgroundColor,
      done: getComputedStyle(bars.done as HTMLElement).backgroundColor,
    });
    const expected = () => ({
      background: colorOf("var(--background)"),
      text: colorOf("var(--foreground)"),
      todo: colorOf("var(--muted-foreground)"),
      in_progress: colorOf("var(--brand-ring)"),
      done: colorOf("var(--success-foreground)"),
    });
    const light = draw();
    expect(light).toEqual(expected());
    document.documentElement.classList.add("dark");
    const dark = draw();
    expect(dark).toEqual(expected());
    expect(dark.background).not.toBe(light.background);
    expect(dark.done).not.toBe(light.done);
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    watcher.disconnect();
    expect(mutated).not.toHaveBeenCalled();
    expect(document.querySelector(".gantt_container")).toBe(container);
    expect(document.querySelector(".gantt_grid_data .gantt_row")).toBe(row);
  });
});

describe("drawing the items", () => {
  it("draws the items once after they and the order of their children are read", async () => {
    const shell = seed();
    seedOutline(shell);
    const original = Gantt.getGanttInstance.bind(Gantt);
    let drawn = 0;
    vi.spyOn(Gantt, "getGanttInstance").mockImplementation((...args) => {
      const instance = original(...args);
      const batch = instance.batchUpdate.bind(instance);
      // The chart takes the items it is given in one batch.
      vi.spyOn(instance, "batchUpdate").mockImplementation((work) => {
        drawn += 1;
        batch(work);
      });
      return instance;
    });
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(barIds()).toHaveLength(5));
    // The order of the children of "e1" was read, and a read that arrived late would draw again.
    expect(shell.callsOf("core_query:list_children")).not.toHaveLength(0);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(drawn).toBe(1);
  });
});

describe("the day the grid's dates are relative to", () => {
  it("relabels the dates when the day changes, with no item changed", async () => {
    const shell = seed();
    seedOutline(shell);
    const view = (today: string) => (
      <div className="flex h-150 flex-col">
        <GanttView onOpenItem={() => {}} projectId="p1" scale="week" today={today} />
      </div>
    );
    const screen = await renderWithCore(view("2026-12-16"));
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const due = () => rowOf("t1")?.querySelector(".gantt_cell:last-child time")?.textContent;
    expect(due()).toBe("6 days ago");
    await screen.rerender(<CoreProvider client={screen.client}>{view("2026-12-17")}</CoreProvider>);
    await vi.waitFor(() => expect(due()).toBe("7 days ago"));
    await screen.rerender(<CoreProvider client={screen.client}>{view("2026-12-18")}</CoreProvider>);
    await vi.waitFor(() => expect(due()).toBe("Dec 10, 2026"));
  });
});

describe("the width of the pane", () => {
  const heads = () => [...document.querySelectorAll(".gantt_grid_head_cell")].map((cell) => cell.textContent);
  const gridWidth = () => (document.querySelector(".gantt_layout_cell.grid_cell") as HTMLElement).offsetWidth;

  it("drops the key column and then the start column as the pane narrows, and brings them back", async () => {
    const shell = seed();
    seedOutline(shell);
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(heads()).toEqual(["Key", "Title", "Start", "Due"]));
    const wide = gridWidth();

    await setViewport(1100, 800);
    await vi.waitFor(() => expect(heads()).toEqual(["Title", "Start", "Due"]));
    await setViewport(1024, 768);
    await vi.waitFor(() => expect(heads()).toEqual(["Title", "Due"]));
    expect(gridWidth()).toBeLessThan(wide);
    expect(rowIds()).toHaveLength(6);
    expect(rowOf("e2")?.textContent).toContain("Later");

    await setViewport(1280, 800);
    await vi.waitFor(() => expect(heads()).toEqual(["Key", "Title", "Start", "Due"]));
    expect(gridWidth()).toBe(wide);
  });

  it("lets the width of the grid be changed by dragging its edge", async () => {
    const shell = seed();
    seedOutline(shell);
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const before = gridWidth();
    const edge = document.querySelector(".gantt_layout_cell.gantt_resizer") as HTMLElement;
    const target = document.querySelector(".gantt_task_bg") as HTMLElement;
    await userEvent.dragAndDrop(edge, target, { targetPosition: { x: 200, y: 100 } } as never);
    await vi.waitFor(() => expect(gridWidth()).not.toBe(before));
  });
});

describe("status colours", () => {
  it("colours the bars of items by the category of their status", async () => {
    const shell = seed();
    addItem(shell, { id: "a", title: "A", start: "2026-12-01", due: "2026-12-02", status: DOING });
    addItem(shell, { id: "b", title: "B", start: "2026-12-01", due: "2026-12-02", status: DONE });
    await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(barIds()).toHaveLength(2));
    expect(barOf("a")?.className).toContain("keel-bar-in_progress");
    expect(barOf("b")?.className).toContain("keel-bar-done");
  });
});
