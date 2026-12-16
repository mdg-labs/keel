import { ParentPicker } from "@/features/items/parent-picker";
import type { ItemDetail_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { PanelSection } from "../panel-section";
import { useItemEdits } from "../use-item-edits";

/**
 * Where the item is in the tree, as a choice: choosing another parent moves the item to the end of
 * that parent's children. A move the core refuses keeps the parent shown and says why.
 */
export function ParentControl({ detail }: { detail: ItemDetail_Serialize }) {
  const { run, errors, pending } = useItemEdits();
  const readOnly = useReadOnly();
  const { node } = detail;

  return (
    <PanelSection title="Parent">
      <ParentPicker
        disabled={pending || readOnly}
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
    </PanelSection>
  );
}
