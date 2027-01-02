import { toastManager } from "@/components/ui/toast";
import { announceDestructive } from "@/features/undo/announce";
import type {
  DependencyId,
  DependencyRow_Serialize,
  DependencyState,
  Node_Serialize,
  NodeId,
} from "@/lib/bindings.gen";
import { CoreError, workspaceSwitches } from "@/lib/core";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";

/** Which end of a dependency the open item is: it waits (`depends_on`) or it is waited for (`blocks`). */
export type Side = "depends_on" | "blocks";

/** A dependency of the open item, with the item at its other end. */
export type DependencyEntry = {
  id: DependencyId;
  side: Side;
  /** The predecessor: the item that has to finish first (`dependency.from`). */
  from: NodeId;
  /** The successor: the item that waits (`dependency.to`). */
  to: NodeId;
  predecessor: Node_Serialize | null;
  successor: Node_Serialize | null;
  state: DependencyState;
};

/** The item at the other end of an entry; `null` when the core could not read it. */
export const otherOf = (entry: DependencyEntry): Node_Serialize | null =>
  entry.side === "depends_on" ? entry.predecessor : entry.successor;

/**
 * The dependencies of the item `id` among the rows of its project: what it depends on (rows whose
 * successor it is, shown with their predecessor) and what it blocks (rows whose predecessor it is,
 * shown with their successor), in the core's order.
 */
export function entriesOf(
  rows: readonly DependencyRow_Serialize[],
  id: NodeId,
): { dependsOn: DependencyEntry[]; blocks: DependencyEntry[] } {
  const dependsOn: DependencyEntry[] = [];
  const blocks: DependencyEntry[] = [];
  for (const row of rows) {
    const { dependency } = row;
    const entry = {
      id: dependency.id,
      from: dependency.from,
      to: dependency.to,
      predecessor: row.predecessor,
      successor: row.successor,
      state: row.state,
    };
    if (dependency.to === id) dependsOn.push({ ...entry, side: "depends_on" });
    if (dependency.from === id) blocks.push({ ...entry, side: "blocks" });
  }
  return { dependsOn, blocks };
}

/** Why a violated dependency is marked: the successor starts on or before the day the predecessor is due. */
export function violationReason(entry: DependencyEntry): string {
  return `${entry.successor?.key ?? "The item"} starts before ${entry.predecessor?.key ?? "the item"} is due`;
}

/** The live dependencies of a project, as the core reads them (`ListDependencies`). */
export function useProjectDependencies(project: NodeId) {
  return useCoreQuery({ type: "list_dependencies", project, include_deleted: false }, "dependencies");
}

/**
 * Adds and removes dependencies through `AddDependency` and `RemoveDependency`. A refusal or a
 * failure is a toast with the core's message and changes nothing; a removal is announced with an
 * Undo when the core left an inverse. Both resolve `false` when the command did not run to its end.
 */
export function useDependencyCommands() {
  const command = useCoreCommand();

  /** Sends `run`; on a failure shows `failed` with the message, except for a read-only refusal and an unknown outcome, which have their own toast. */
  async function send(run: Parameters<typeof command.mutateAsync>[0], failed: string) {
    const switches = workspaceSwitches();
    try {
      return await command.mutateAsync(run);
    } catch (failure) {
      if (switches !== workspaceSwitches()) return null;
      if (failure instanceof CoreError && (failure.readOnly || failure.outcomeUnknown)) return null;
      const message = failure instanceof Error ? failure.message : String(failure);
      toastManager.add({ type: "error", title: failed, description: message });
      return null;
    }
  }

  async function add(from: NodeId, to: NodeId): Promise<boolean> {
    return (await send({ type: "add_dependency", from, to }, "Could not add the dependency")) !== null;
  }

  async function remove(entry: DependencyEntry): Promise<boolean> {
    const switches = workspaceSwitches();
    const done = await send(
      { type: "remove_dependency", from: entry.from, to: entry.to },
      "Could not remove the dependency",
    );
    if (done === null) return false;
    if (switches === workspaceSwitches()) {
      announceDestructive(done, {
        title: "Dependency removed",
        description: `${entry.successor?.key ?? "An unavailable item"} no longer waits for ${entry.predecessor?.key ?? "an unavailable item"}`,
      });
    }
    return true;
  }

  return { add, remove, pending: command.isPending };
}
