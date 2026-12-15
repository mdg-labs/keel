import { useState } from "react";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { installDetailCore } from "../detail-core";
import { ItemDetailPanel } from "../panel";
import { hierarchySlot } from "./hierarchy";

export type Core = ReturnType<typeof installDetailCore>;

/** The refusals of `MoveItem`, worded as the core words them (`crates/keel-core/src/error.rs`). */
export const REFUSALS = {
  parentKind: { kind: "validation", message: "invalid: a Task cannot be placed under a Task" },
  ownSubtree: {
    kind: "validation",
    message: "invalid: moving e1 under t1 would put it inside its own subtree",
  },
  otherProject: { kind: "validation", message: "invalid: t1 is not in the same project as e2" },
} as const;

/**
 * A core with the project `p1` (workflow `w1`) and under it the epics `e1` and `e2`, the tasks
 * `t1`, `t2` and `t3` under `e1` in that order, and the subtask `s1` under `t1`.
 */
export function seed(): Core {
  const core = installDetailCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  core.state.projects.push(project);
  core.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  core.state.people.push(person(PERSON, "Me"));
  const add = (id: string, kind: "epic" | "task" | "subtask", key: string, title: string, parent: string) => {
    const item = node(id, kind, key, title);
    item.status = "s-todo";
    core.state.items.push(item);
    if (parent !== "p1") core.state.parents.set(id, parent);
  };
  add("e1", "epic", "KEEL-1", "Docs epic", "p1");
  add("e2", "epic", "KEEL-2", "Other epic", "p1");
  add("t1", "task", "KEEL-3", "Write the docs", "e1");
  add("t2", "task", "KEEL-4", "Second task", "e1");
  add("t3", "task", "KEEL-5", "Third task", "e1");
  add("s1", "subtask", "KEEL-6", "Proofread", "t1");
  return core;
}

function Harness({ initial, onOpenProject }: { initial: string; onOpenProject: (id: string) => void }) {
  const [itemId, setItemId] = useState<string | undefined>(initial);
  return (
    <ItemDetailPanel
      itemId={itemId}
      onClose={() => setItemId(undefined)}
      slots={{ hierarchy: hierarchySlot({ onOpenItem: setItemId, onOpenProject }) }}
    />
  );
}

/**
 * Renders the detail panel of `itemId` with the hierarchy section; opening an item shows it in the
 * panel. `readOnly` has it know the workspace is read-only, as the shell does once it has opened it.
 */
export async function openPanel(
  itemId: string,
  onOpenProject: (id: string) => void = () => {},
  options: { readOnly?: boolean } = {},
) {
  const { client } = await renderWithCore(<Harness initial={itemId} onOpenProject={onOpenProject} />);
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
}
