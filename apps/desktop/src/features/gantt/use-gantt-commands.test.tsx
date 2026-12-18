// The turn of the Gantt edits, on the hook alone: a host that draws nothing and is drawn again only
// by what the hook and its reads tell it, so that a turn that waits for a commit nothing makes shows.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { renderWithCore } from "@/test/render-core";
import { useProjectDependencies } from "@/features/item-detail/dependencies/use-dependencies";
import type { GanttItem } from "./data";
import type { GanttEdits } from "./edits";
import type { GanttLink } from "./links";
import { seed, seedLinks, NOW, resetKeys } from "./test-support";
import { useGanttCommands } from "./use-gantt-commands";

beforeEach(() => {
  resetKeys();
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  window.localStorage.clear();
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const item = (id: string, over: Partial<GanttItem> = {}): GanttItem => ({
  id,
  parent: null,
  home: "p1",
  kind: "task",
  key: `KEEL-${id}`,
  title: id,
  start: "2026-12-01",
  due: "2026-12-05",
  category: "todo",
  overdue: false,
  violations: [],
  ...over,
});

const ITEMS = [item("b"), item("d")];
const NO_LINKS: readonly GanttLink[] = [];
const frames = () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));

describe("the turn of a link edit", () => {
  it("is given back when the dependencies read again unchanged, with no commit of the host to wait for", async () => {
    const shell = seed();
    seedLinks(shell);
    const host: { edits: GanttEdits | null } = { edits: null };
    // The dependencies are read by a component of their own, so that the host is drawn again only for what its hook does.
    function Reads() {
      useProjectDependencies("p1");
      return null;
    }
    function Host() {
      host.edits = useGanttCommands({
        projectId: "p1",
        items: ITEMS,
        links: NO_LINKS,
        today: "2026-12-16",
        announce: () => {},
      }).edits;
      return <Reads />;
    }
    await renderWithCore(<Host />);
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_dependencies")).toHaveLength(1));
    await vi.waitFor(() => expect(host.edits).not.toBeNull());
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    // The dependency is gone again (removed elsewhere) by the time the dependencies are read.
    internals.invoke = async (command, args, options) => {
      const answer = await invoke(command, args, options);
      const edit = command === "core_execute" ? (args as { command: { type: string } }).command : null;
      if (edit?.type === "add_dependency") {
        shell.state.dependencies = shell.state.dependencies.filter((entry) => entry.id === "dep1" || entry.id === "dep2");
      }
      return answer;
    };
    // The read of the dependencies is slow: the page has drawn what the command changed when it answers.
    const release = hold(shell, "core_query:list_dependencies");
    host.edits?.addLink("b", "d");
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_dependencies").length).toBeGreaterThanOrEqual(2));
    await frames();
    await frames();
    expect(host.edits?.allowed()).toBe(false);
    release();
    await vi.waitFor(() => expect(host.edits?.allowed()).toBe(true));
  });
});

/** Holds the answers of a call until the returned function runs. */
function hold(shell: ReturnType<typeof seed>, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}
