import { ParentPicker } from "@/features/items/parent-picker";
import type { ItemDetail_Serialize } from "@/lib/bindings.gen";
import { useItemEdits } from "../use-item-edits";

/**
 * Where the item is in the tree, as a choice: choosing another parent moves the item to the end of
 * that parent's children. A move the core refuses keeps the parent shown and says why.
 */
export function ParentControl({ detail }: { detail: ItemDetail_Serialize }) {
  const { run, errors, pending } = useItemEdits();
  const { node } = detail;

  return (
    <div className="flex flex-col gap-1.5">
      <p className="text-muted-foreground text-sm">Parent</p>
      <ParentPicker
        disabled={pending}
        invalid={errors.parent !== undefined}
        item={node}
        onChange={(parent) =>
          void run("parent", {
            type: "move_item",
            id: node.id,
            new_parent: parent,
            place: { type: "last" },
          })
        }
        projectId={detail.project}
        value={detail.parent}
      />
      {errors.parent ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {errors.parent}
        </p>
      ) : null}
    </div>
  );
}
