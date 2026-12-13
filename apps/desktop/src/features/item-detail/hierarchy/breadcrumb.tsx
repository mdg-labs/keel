import { useQuery } from "@tanstack/react-query";
import { Fragment } from "react";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, Node_Serialize, NodeId } from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";

/** The tree has four levels, so a chain longer than this is not one. */
const MAX_DEPTH = 4;

/**
 * The nodes above an item, from its project down to the node it is shown under: each is read
 * through the parent of the one below. The key starts with a `get_item` query so that a change to
 * any item refreshes the chain (`core-events.ts`).
 */
function useAncestors(detail: ItemDetail_Serialize) {
  const { parent, project } = detail;
  return useQuery<Node_Serialize[], CoreError>({
    queryKey: [
      CORE_QUERY_KEY,
      { type: "get_item", id: parent, include_deleted: false },
      "ancestors",
      project,
    ],
    queryFn: async () => {
      const chain: Node_Serialize[] = [];
      let id: NodeId = parent;
      for (let depth = 0; depth < MAX_DEPTH; depth += 1) {
        if (id === project) {
          const root = await ask({ type: "get_project", id }, "project");
          if (root === null) throw new Error("This item's project no longer exists.");
          return [root, ...chain];
        }
        const ancestor = await ask({ type: "get_item", id, include_deleted: false }, "item");
        if (ancestor === null) throw new Error(`An ancestor of this item (${id}) no longer exists.`);
        chain.unshift(ancestor.node);
        id = ancestor.parent;
      }
      throw new Error("This item's parents do not lead to its project.");
    },
  });
}

/**
 * The project and the epic or task an item is under, as links: the project opens through
 * `onOpenProject`, an item in the panel through `onOpenItem`.
 */
export function ItemBreadcrumb({
  detail,
  onOpenItem,
  onOpenProject,
}: {
  detail: ItemDetail_Serialize;
  onOpenItem: (id: NodeId) => void;
  onOpenProject: (id: NodeId) => void;
}) {
  const ancestors = useAncestors(detail);

  if (ancestors.isError) {
    return (
      <ErrorState
        error={ancestors.error}
        onRetry={() => void ancestors.refetch()}
        title="The place of the item could not be loaded"
      />
    );
  }
  if (ancestors.isPending) {
    return <Skeleton aria-label="Loading the place of the item" className="h-5 w-48" role="status" />;
  }

  return (
    <Breadcrumb>
      <BreadcrumbList>
        {ancestors.data.map((node, index) => (
          <Fragment key={node.id}>
            {index > 0 ? <BreadcrumbSeparator /> : null}
            <BreadcrumbItem>
              <BreadcrumbLink
                render={
                  <button
                    onClick={() => (node.kind === "project" ? onOpenProject(node.id) : onOpenItem(node.id))}
                    type="button"
                  />
                }
              >
                {node.title}
              </BreadcrumbLink>
            </BreadcrumbItem>
          </Fragment>
        ))}
      </BreadcrumbList>
    </Breadcrumb>
  );
}
