import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { seed } from "@/features/item-detail/hierarchy/test-harness";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ParentPicker } from "./parent-picker";

/** The picker of the item `id` of the seeded core, which shows `value` as its parent now. */
async function open(core: ReturnType<typeof seed>, id: string, value: string) {
  const item = core.state.items.find((candidate) => candidate.id === id);
  if (!item) throw new Error(`no item ${id}`);
  const onChange = vi.fn();
  await renderWithCore(<ParentPicker item={item} onChange={onChange} projectId="p1" value={value} />);
  return onChange;
}

async function options(): Promise<string[]> {
  await page.getByRole("combobox", { name: "Parent", exact: true }).click();
  const popup = [...document.querySelectorAll("[role=listbox]")].at(-1);
  return [...(popup?.querySelectorAll("[role=option]") ?? [])].map((option) =>
    (option.textContent ?? "").trim(),
  );
}

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("the parent picker", () => {
  it("shows the current parent", async () => {
    const core = seed();
    await open(core, "t1", "e1");
    await expect
      .element(page.getByRole("combobox", { name: "Parent", exact: true }))
      .toHaveValue("KEEL-1 Docs epic");
  });

  it("offers a task the project and the epics, and not the tasks, subtasks or the item", async () => {
    const core = seed();
    await open(core, "t1", "e1");
    expect(await options()).toEqual(["KEEL Keel", "KEEL-1 Docs epic", "KEEL-2 Other epic"]);
  });

  it("offers an epic only the project", async () => {
    const core = seed();
    await open(core, "e1", "p1");
    expect(await options()).toEqual(["KEEL Keel"]);
  });

  it("offers a subtask only the tasks", async () => {
    const core = seed();
    await open(core, "s1", "t1");
    expect(await options()).toEqual(["KEEL-3 Write the docs", "KEEL-4 Second task", "KEEL-5 Third task"]);
  });

  it("leaves out what is in the item's own subtree", async () => {
    const core = seed();
    // The epic `e2` is shown under the task `t1`, so it is in its subtree.
    core.state.parents.set("e2", "t1");
    await open(core, "t1", "e1");
    expect(await options()).toEqual(["KEEL Keel", "KEEL-1 Docs epic"]);
  });

  it("reports the parent chosen, and nothing for the one it already has", async () => {
    const core = seed();
    const onChange = await open(core, "t1", "e1");
    await page.getByRole("combobox", { name: "Parent", exact: true }).click();
    await page.getByRole("option", { name: "KEEL-1 Docs epic", exact: true }).click();
    expect(onChange).not.toHaveBeenCalled();
    await page.getByRole("combobox", { name: "Parent", exact: true }).click();
    await page.getByRole("option", { name: "KEEL-2 Other epic", exact: true }).click();
    expect(onChange).toHaveBeenCalledExactlyOnceWith("e2");
  });

  it("reads only the epics and tasks of the item's project, up to the largest page", async () => {
    const core = seed();
    await open(core, "t1", "e1");
    await expect.element(page.getByRole("combobox", { name: "Parent", exact: true })).toBeInTheDocument();
    expect(core.queriesOf("items")).toEqual([
      {
        type: "items",
        filter: {
          type: "and",
          value: [
            { type: "predicate", value: { type: "project", projects: ["p1"] } },
            { type: "predicate", value: { type: "kind", kinds: ["epic"] } },
          ],
        },
        page: { limit: 1000, offset: 0 },
      },
    ]);
  });

  it("shows a loading state while the parents are read", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.gates.set("items", new Promise<void>((resolve) => (release = resolve)));
    await open(core, "t1", "e1");
    await expect.element(page.getByRole("status", { name: "Loading parents" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("combobox", { name: "Parent", exact: true })).toBeInTheDocument();
  });

  it("shows why the parents could not be read, and reads them again on retry", async () => {
    const core = seed();
    core.state.failNextQuery.set("items", { kind: "storage", message: "The index is gone." });
    await open(core, "t1", "e1");
    await expect.element(page.getByText("The index is gone.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("combobox", { name: "Parent", exact: true })).toBeInTheDocument();
  });
});

describe("the parent picker beyond the candidate page", () => {
  /** A project with 1,001 epics, one more than the page holds, and the task `t1` after them. */
  function crowded() {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    for (let index = 0; index <= 1000; index += 1) {
      shell.state.items.push(
        node(`e${index}`, "epic", `KEEL-${index + 1}`, index === 1000 ? "Far epic" : `Epic ${index + 1}`),
      );
    }
    shell.state.items.push(node("t1", "task", "KEEL-2000", "Moving task"));
    return shell;
  }

  async function openCrowded(shell: ReturnType<typeof installMockCore>, value: string) {
    const item = shell.state.items.find((candidate) => candidate.id === "t1");
    if (!item) throw new Error("no item t1");
    await renderWithCore(<ParentPicker item={item} onChange={vi.fn()} projectId="p1" value={value} />);
  }

  const picker = () => page.getByRole("combobox", { name: "Parent", exact: true });

  it("shows the key and title of a current parent that is not among the listed candidates", async () => {
    const shell = crowded();
    await openCrowded(shell, "e1000");
    await expect.element(picker()).toHaveValue("KEEL-1001 Far epic");
    expect(shell.callsOf("core_query:items")).toHaveLength(1);
    expect(
      shell.callsOf("core_query:get_item").map((call) => (call.payload as { query: { id: string } }).query.id),
    ).toEqual(["e1000"]);
    await expect.element(page.getByText("Only the first 1,000 are listed.")).toBeInTheDocument();
  });

  it("reads nothing more for a current parent that is listed", async () => {
    const shell = crowded();
    await openCrowded(shell, "e5");
    await expect.element(picker()).toHaveValue("KEEL-6 Epic 6");
    expect(shell.callsOf("core_query:get_item")).toHaveLength(0);
  });

  it("shows a loading state, never the ID, while the current parent is read", async () => {
    const shell = crowded();
    let release: () => void = () => {};
    shell.state.gates.set("core_query:get_item", new Promise<void>((resolve) => (release = resolve)));
    await openCrowded(shell, "e1000");
    await expect.element(page.getByRole("status", { name: "Loading parents" })).toBeInTheDocument();
    expect(picker().elements()).toHaveLength(0);
    release();
    await expect.element(picker()).toHaveValue("KEEL-1001 Far epic");
  });

  it("shows why the current parent could not be read, and reads it again on retry", async () => {
    const shell = crowded();
    shell.state.failNext.set(
      "core_query:get_item",
      refuse({ kind: "storage", message: "The parent is gone." }),
    );
    await openCrowded(shell, "e1000");
    await expect.element(page.getByText("The parent is gone.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(picker()).toHaveValue("KEEL-1001 Far epic");
  });
});
