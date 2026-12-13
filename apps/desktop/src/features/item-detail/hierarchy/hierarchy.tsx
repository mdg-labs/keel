import type { ReactNode } from "react";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import { ItemBreadcrumb } from "./breadcrumb";
import { ChildrenSection } from "./children";
import { ParentControl } from "./parent-control";

/** How the hierarchy section opens what it links to: the project's page, or an item in the panel. */
export type HierarchyActions = {
  onOpenItem: (id: NodeId) => void;
  onOpenProject: (id: NodeId) => void;
};

/** Where an item is in the tree: its ancestors, its parent and its children. */
export function ItemHierarchy({
  detail,
  onOpenItem,
  onOpenProject,
}: { detail: ItemDetail_Serialize } & HierarchyActions) {
  return (
    <div className="flex flex-col gap-4">
      <ItemBreadcrumb detail={detail} onOpenItem={onOpenItem} onOpenProject={onOpenProject} />
      <ParentControl detail={detail} />
      <ChildrenSection detail={detail} onOpenItem={onOpenItem} />
    </div>
  );
}

/** The `hierarchy` slot of the detail panel. */
export function hierarchySlot(
  actions: HierarchyActions,
): (detail: ItemDetail_Serialize) => ReactNode {
  return (detail) => <ItemHierarchy detail={detail} {...actions} />;
}
