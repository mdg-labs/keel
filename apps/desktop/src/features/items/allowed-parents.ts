import type { ItemRow_Serialize, Node_Serialize, NodeId, NodeKind } from "@/lib/bindings.gen";

/** The kinds of item the "New item" dialog creates; a project is created elsewhere. */
export type ItemKind = Exclude<NodeKind, "project">;

export const ITEM_KINDS: readonly { value: ItemKind; label: string }[] = [
  { value: "epic", label: "Epic" },
  { value: "task", label: "Task" },
  { value: "subtask", label: "Subtask" },
];

/** The kinds of node each kind of item may sit under (the hierarchy rule of `CreateItem`). */
const PARENT_KINDS: Record<ItemKind, readonly NodeKind[]> = {
  epic: ["project"],
  task: ["project", "epic"],
  subtask: ["task"],
};

/** The kinds of parent a project's items have to be read for: every parent but the project itself. */
export function parentKindsToRead(kind: ItemKind): ("epic" | "task")[] {
  return PARENT_KINDS[kind].filter((parent): parent is "epic" | "task" => parent !== "project");
}

/**
 * The nodes a new item of `kind` can be created under: the project, when the hierarchy allows
 * it, and the live nodes of `candidates` of an allowed kind, in the order they are given.
 */
export function allowedParents(
  kind: ItemKind,
  project: Node_Serialize,
  candidates: readonly Node_Serialize[],
): Node_Serialize[] {
  const allowed = PARENT_KINDS[kind];
  return [project, ...candidates].filter((node) => allowed.includes(node.kind) && !node.tombstone);
}

/** Why a kind has no parent to offer, for a project that has none of the kinds above it. */
export function noParentMessage(kind: ItemKind): string {
  switch (kind) {
    case "subtask":
      return "A subtask goes under a task, and this project has no task yet. Create a task first.";
    case "task":
      return "A task goes under the project or an epic.";
    case "epic":
      return "An epic goes under the project.";
  }
}

/** The parent to preselect: the project for an epic or task, the only choice there is otherwise. */
export function defaultParent(
  kind: ItemKind,
  project: Node_Serialize,
  parents: readonly Node_Serialize[],
): string | null {
  if (kind !== "subtask") return project.id;
  return parents.length === 1 ? (parents[0]?.id ?? null) : null;
}

/** The kind of item an item of `kind` can have as a child, or `null` for a subtask. */
export function childKind(kind: ItemKind): ItemKind | null {
  switch (kind) {
    case "epic":
      return "task";
    case "task":
      return "subtask";
    case "subtask":
      return null;
  }
}

/**
 * The nodes the item can be moved under: what the hierarchy allows for its kind (see
 * `allowedParents`), in its own project, without the item itself and without anything in its own
 * subtree. `rows` are the project's items with the node each is shown under, so that an item
 * whose chain of parents leads to `item` is recognized as in its subtree.
 */
export function movableParents(
  item: Node_Serialize,
  project: Node_Serialize,
  rows: readonly Pick<ItemRow_Serialize, "node" | "shown_parent">[],
): Node_Serialize[] {
  if (item.kind === "project") return [];
  const parentOf = new Map(rows.map((row) => [row.node.id, row.shown_parent]));
  const inSubtree = (id: NodeId): boolean => {
    const seen = new Set<NodeId>();
    for (let at = parentOf.get(id); at; at = parentOf.get(at)) {
      if (at === item.id) return true;
      if (seen.has(at)) return false;
      seen.add(at);
    }
    return false;
  };
  const candidates = rows
    .map((row) => row.node)
    .filter((node) => node.id !== item.id && !inSubtree(node.id));
  return allowedParents(item.kind, project, candidates);
}
