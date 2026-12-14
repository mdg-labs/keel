import type { ReactNode } from "react";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import type { PathActions } from "../header";
import { ChildrenSection } from "./children";
import { ParentControl } from "./parent-control";

/** How the hierarchy opens what it links to: the project's page, or an item in the panel. */
export type HierarchyActions = PathActions;

/** Where an item is in the tree: its parent and its children. */
export function ItemHierarchy({
  detail,
  onOpenItem,
}: {
  detail: ItemDetail_Serialize;
  onOpenItem: (id: NodeId) => void;
}) {
  return (
    <div className="flex flex-col gap-4">
      <ParentControl detail={detail} />
      <ChildrenSection detail={detail} onOpenItem={onOpenItem} />
    </div>
  );
}

/**
 * The `hierarchy` slot of the detail panel. It also carries how the path in the panel's header bar
 * opens the project and the items above the open one, so that the navigation stays in one place.
 */
export type HierarchySlot = ((detail: ItemDetail_Serialize) => ReactNode) & {
  pathActions: PathActions;
};

export function hierarchySlot(actions: HierarchyActions): HierarchySlot {
  return Object.assign(
    (detail: ItemDetail_Serialize) => <ItemHierarchy detail={detail} onOpenItem={actions.onOpenItem} />,
    { pathActions: actions },
  );
}
