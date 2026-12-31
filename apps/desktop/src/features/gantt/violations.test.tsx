// The mark of a violated dependency on the rows of the Gantt grid (docs/design.md section 6.12):
// the warning icon next to the key, and the tooltip that names the predecessors.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { setViewport } from "@/test/viewport";
import {
  addItem,
  barOf,
  linkIds,
  NOW,
  resetKeys,
  rowIds,
  rowOf,
  seed,
  seedLinks,
  type Shell,
  untilDrawn,
} from "./test-support";

/** The chart of `seedLinks` and one more item, `x` (KEEL-6, starts on the 20th), after `u` which has no dates: an unscheduled dependency. */
async function chart() {
  const shell = seed();
  seedLinks(shell);
  addItem(shell, { id: "x", title: "After undated", start: "2026-12-20" });
  shell.state.dependencies.push(dependency("dep3", "u", "x"));
  const app = await renderApp("/projects/p1/gantt");
  await untilDrawn(() => {
    expect(rowIds()).toHaveLength(6);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });
  return { shell, ...app };
}

const markOf = (id: string) => rowOf(id)?.querySelector<HTMLElement>(".keel-violation") ?? null;
const marked = () => rowIds().filter((id) => markOf(id as string) !== null);

/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.color = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  return color;
}

/** Holds the answers of a call until the returned function runs. */
function hold(shell: Shell, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

beforeEach(async () => {
  resetKeys();
  await setViewport(1280, 800);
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
  window.localStorage.clear();
});

describe("the mark of a violated dependency", () => {
  it("is on the row of the successor of a violated dependency only, next to its key, as a 12 px icon in the destructive colour", async () => {
    await chart();
    // `c` starts before `a` is due; `b` (kept) and `x` (unscheduled) are successors too.
    await vi.waitFor(() => expect(marked()).toEqual(["c"]));
    const mark = markOf("c") as HTMLElement;
    expect(mark.previousElementSibling?.classList.contains("keel-key")).toBe(true);
    expect(mark.previousElementSibling?.textContent).toBe("KEEL-3");
    const box = mark.getBoundingClientRect();
    expect([box.width, box.height]).toEqual([12, 12]);
    expect(getComputedStyle(mark).color).toBe(tokenColor("destructive"));
    expect(mark.getAttribute("role")).toBe("img");
    expect(mark.getAttribute("aria-label")).toBe("Starts before KEEL-1 is due");
  });

  it("names every predecessor in the name and in the tooltip", async () => {
    const shell = seed();
    seedLinks(shell);
    // `d` is due on the 18th, after `c` starts: `c` starts before both `a` and `d` are due.
    shell.state.dependencies.push(dependency("dep3", "d", "c"));
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(markOf("c")).not.toBeNull());
    const mark = markOf("c") as HTMLElement;
    expect(mark.getAttribute("aria-label")).toBe("Starts before KEEL-1 is due, Starts before KEEL-4 is due");
    await userEvent.hover(mark);
    await vi.waitFor(() => {
      const tip = document.querySelector<HTMLElement>(".gantt_tooltip");
      expect(tip?.innerHTML).toBe("Starts before KEEL-1 is due<br>Starts before KEEL-4 is due");
    });
  });

  it("keeps the mark beside the title when the pane is too narrow for the key column", async () => {
    await chart();
    await vi.waitFor(() => expect(marked()).toEqual(["c"]));
    await setViewport(1024, 768);
    await vi.waitFor(() => expect(rowOf("c")?.querySelector(".keel-key")).toBeNull());
    await vi.waitFor(() => expect(markOf("c")).not.toBeNull());
    expect(markOf("c")?.previousElementSibling?.classList.contains("keel-title")).toBe(true);
    expect(marked()).toEqual(["c"]);
  });

  it("follows the dependencies and the dates read from the core, without a remount", async () => {
    const { shell } = await chart();
    await vi.waitFor(() => expect(marked()).toEqual(["c"]));
    const root = document.querySelector(".gantt_container");

    // A dependency another process added: `d` starts after `b` is due.
    shell.state.dependencies.push(dependency("dep4", "b", "d"));
    await shell.emitChange([{ type: "dependency", id: "dep4" }]);
    await vi.waitFor(() => expect(marked()).toEqual(["c"]));
    // `b` moved elsewhere to end after `d` starts.
    const moved = shell.state.items.find((item) => item.id === "b");
    if (moved) moved.due_date = "2026-12-15";
    await shell.emitChange([{ type: "item", id: "b" }]);
    await vi.waitFor(() => expect(marked()).toEqual(["c", "d"]));
    expect(markOf("d")?.getAttribute("aria-label")).toBe("Starts before KEEL-2 is due");

    // A dependency removed elsewhere takes its mark away.
    for (const row of shell.state.dependencies) {
      if (row.id === "dep2") row.tombstone = { deleted_at: 1, deleted_by: "u1" };
    }
    await shell.emitChange([{ type: "dependency", id: "dep2" }]);
    await vi.waitFor(() => expect(marked()).toEqual(["d"]));
    expect(document.querySelector(".gantt_container")).toBe(root);
  });

  it("appears on the row of a bar that is dragged before its predecessor is due, once the core has answered the dependencies", async () => {
    const { shell } = await chart();
    await vi.waitFor(() => expect(marked()).toEqual(["c"]));
    const release = hold(shell, "core_query:list_dependencies");
    const bar = barOf("b") as HTMLElement;
    const box = bar.getBoundingClientRect();
    const lane = document.querySelector(".gantt_task_bg") as HTMLElement;
    const day = 72 / 7;
    // Five days earlier: it starts on the 3rd, before `a` is due on the 5th.
    await userEvent.dragAndDrop(bar, lane, {
      sourcePosition: { x: box.width / 2, y: box.height / 2 },
      targetPosition: {
        x: box.left + box.width / 2 - 5 * day - lane.getBoundingClientRect().left,
        y: box.top + box.height / 2 - lane.getBoundingClientRect().top,
      },
      force: true,
    } as never);
    await vi.waitFor(() => expect(shell.callsOf("core_execute:update_item")).toHaveLength(1));
    expect(shell.state.items.find((item) => item.id === "b")?.start_date).toBe("2026-12-03");
    // The core has not answered the dependencies: no mark that it did not answer.
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(markOf("b")).toBeNull();
    release();
    await vi.waitFor(() => expect(markOf("b")?.getAttribute("aria-label")).toBe("Starts before KEEL-1 is due"));
    expect(marked()).toEqual(["b", "c"]);
  });
});
