import { useEffect, useState } from "react";
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { FormError } from "@/components/form-field";
import { closeUnlessPending } from "@/components/pending-dialog";
import { Button } from "@/components/ui/button";
import { announceDestructive } from "@/features/undo/announce";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";

/** The most items whose children are read to count what a deletion takes with it. */
const MAX_PARENTS_READ = 200;

/** What is known of the items below the one being deleted. */
type Below =
  | { state: "counting" }
  | { state: "counted"; count: number; atLeast: boolean }
  | { state: "failed" };

/**
 * The live items below `root` at any depth, counted by reading the children of each (`ListChildren`
 * lists one level; a `Parent` filter on `Items` would count the direct children only). A subtask has
 * no children and is not read, and the walk stops after `MAX_PARENTS_READ` reads with what it has
 * counted, which is then a lower bound.
 */
async function countBelow(root: string, active: () => boolean) {
  const queue = [root];
  const seen = new Set(queue);
  let reads = 0;
  let count = 0;
  while (queue.length > 0) {
    if (reads === MAX_PARENTS_READ) return { count, atLeast: true };
    const parent = queue.shift() as string;
    reads += 1;
    const page = await ask({ type: "list_children", parent }, "items");
    if (!active()) return { count, atLeast: false };
    for (const { node } of page.rows) {
      if (seen.has(node.id)) continue;
      seen.add(node.id);
      count += 1;
      if (node.kind !== "subtask") queue.push(node.id);
    }
  }
  return { count, atLeast: false };
}

function useItemsBelow(item: Pick<Node_Serialize, "id" | "kind">): Below {
  const leaf = item.kind === "subtask";
  const [below, setBelow] = useState<Below>(
    leaf ? { state: "counted", count: 0, atLeast: false } : { state: "counting" },
  );
  useEffect(() => {
    if (leaf) return;
    let active = true;
    countBelow(item.id, () => active).then(
      (counted) => {
        if (active) setBelow({ state: "counted", ...counted });
      },
      () => {
        if (active) setBelow({ state: "failed" });
      },
    );
    return () => {
      active = false;
    };
  }, [item.id, leaf]);
  return below;
}

const RESTORE = "you can restore it from there";

function consequence(below: Below): string {
  if (below.state === "counting") {
    return `It moves to the trash with any items below it, and ${RESTORE}.`;
  }
  if (below.state === "failed") return `It moves to the trash with its sub-items, and ${RESTORE}.`;
  if (below.count === 0) return `It moves to the trash, and ${RESTORE}.`;
  const items = `${below.atLeast ? "at least " : ""}${below.count} ${below.count === 1 ? "item" : "items"}`;
  return `It and the ${items} below it move to the trash, and you can restore them from there.`;
}

/**
 * The confirmation before an item is deleted: it names how many items are deleted with it (the
 * count is read while the dialog is open, and never holds the dialog back). A deleted item moves to
 * the trash and can be restored from there, or at once from the toast. It is mounted while it is
 * open; `onClose` unmounts it, and `onDeleted` runs once the core has deleted the item, before that.
 * It cannot be dismissed while the command runs, and its button is disabled in a read-only
 * workspace (also when the workspace became read-only while it was open).
 */
export function DeleteItemDialog({
  item,
  onDeleted,
  onClose,
}: {
  item: Pick<Node_Serialize, "id" | "kind" | "key" | "title">;
  onDeleted?: () => void;
  onClose: () => void;
}) {
  const command = useCoreCommand();
  const below = useItemsBelow(item);
  const [error, setError] = useState<string | null>(null);
  const readOnly = useReadOnly();

  async function confirm() {
    if (readOnly) return;
    setError(null);
    try {
      const done = await command.mutateAsync({ type: "delete_item", id: item.id });
      announceDestructive(done, { title: `Deleted ${item.key}`, description: item.title });
      onDeleted?.();
      onClose();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }

  return (
    <AlertDialog
      onOpenChange={closeUnlessPending(command.isPending, (open) => {
        if (!open) onClose();
      })}
      open
    >
      <AlertDialogPopup>
        <AlertDialogHeader>
          <AlertDialogTitle>
            Delete {item.key} {item.title}?
          </AlertDialogTitle>
          <AlertDialogDescription>{consequence(below)}</AlertDialogDescription>
        </AlertDialogHeader>
        {error ? <FormError className="px-6 pb-6">{error}</FormError> : null}
        <AlertDialogFooter>
          <AlertDialogClose disabled={command.isPending} render={<Button variant="outline" />}>
            Cancel
          </AlertDialogClose>
          <Button
            disabled={command.isPending || readOnly}
            onClick={() => void confirm()}
            variant="destructive"
          >
            Delete item
          </Button>
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  );
}
