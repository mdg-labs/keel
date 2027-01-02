import type { ReactNode } from "react";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import type { PathActions } from "../header";
import { ChildrenSection } from "./children";

/** How the hierarchy opens what it links to: the project's page, or an item in the panel. */
export type HierarchyActions = PathActions;

/** What is below an item in the tree; what is above it is the path in the panel's header bar. */
export function ItemHierarchy({
  detail,
  onOpenItem,
}: {
  detail: ItemDetail_Serialize;
  onOpenItem: (id: NodeId) => void;
}) {
  return <ChildrenSection detail={detail} onOpenItem={onOpenItem} />;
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
