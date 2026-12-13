import { ArrowDownIcon, ArrowUpIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { childKind, ITEM_KINDS } from "@/features/items/allowed-parents";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, ItemRow_Serialize, NodeId, Place } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { useItemEdits } from "../use-item-edits";

const kindLabel = (kind: string) => ITEM_KINDS.find((candidate) => candidate.value === kind)?.label ?? kind;

/** Where the child at `index` goes to move one place up (`-1`) or down (`1`), among `children`. */
export function placeAfterMove(
  children: readonly ItemRow_Serialize[],
  index: number,
  direction: -1 | 1,
): Place {
  if (direction === 1) {
    const next = children[index + 1];
    return next ? { type: "after", value: next.node.id } : { type: "last" };
  }
  const before = children[index - 2];
  return before ? { type: "after", value: before.node.id } : { type: "first" };
}

function ChildRow({
  row,
  index,
  count,
  disabled,
  onOpen,
  onMove,
}: {
  row: ItemRow_Serialize;
  index: number;
  count: number;
  disabled: boolean;
  onOpen: () => void;
  onMove: (direction: -1 | 1) => void;
}) {
  const { node } = row;
  return (
    <li className="flex items-center gap-2">
      <Button
        className="min-w-0 flex-1 justify-start"
        onClick={onOpen}
        size="sm"
        title={`${node.key} ${node.title}`}
        variant="ghost"
      >
        <Badge variant="outline">{kindLabel(node.kind)}</Badge>
        <span className="font-mono text-muted-foreground text-xs">{node.key}</span>
        <span className="truncate">{node.title}</span>
      </Button>
      <Button
        aria-label={`Move ${node.key} up`}
        disabled={disabled || index === 0}
        onClick={() => onMove(-1)}
        size="icon-xs"
        variant="ghost"
      >
        <ArrowUpIcon />
      </Button>
      <Button
        aria-label={`Move ${node.key} down`}
        disabled={disabled || index === count - 1}
        onClick={() => onMove(1)}
        size="icon-xs"
        variant="ghost"
      >
        <ArrowDownIcon />
      </Button>
    </li>
  );
}

/**
 * The items under an item, in the tree's order: each opens in the panel and moves up or down among
 * its siblings, and "Add child" opens the create dialog for the kind of item the hierarchy allows
 * under this one (a subtask has none).
 */
export function ChildrenSection({
  detail,
  onOpenItem,
}: {
  detail: ItemDetail_Serialize;
  onOpenItem: (id: NodeId) => void;
}) {
  const parent = detail.node;
  const children = useCoreQuery({ type: "list_children", parent: parent.id }, "items");
  const { run, errors, pending } = useItemEdits();
  const [adding, setAdding] = useState(false);
  const kind = parent.kind === "project" ? null : childKind(parent.kind);

  let body;
  if (children.isError) {
    body = (
      <ErrorState
        error={children.error}
        onRetry={() => void children.refetch()}
        title="The child items could not be loaded"
      />
    );
  } else if (children.isPending) {
    body = (
      <div aria-label="Loading child items" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-8 w-full" />
        <Skeleton className="h-8 w-full" />
      </div>
    );
  } else if (children.data.rows.length === 0) {
    body = (
      <Empty className="py-4 md:py-4">
        <EmptyHeader>
          <EmptyTitle className="text-sm">No child items</EmptyTitle>
        </EmptyHeader>
      </Empty>
    );
  } else {
    const rows = children.data.rows;
    body = (
      <ul className="flex flex-col gap-1">
        {rows.map((row, index) => (
          <ChildRow
            count={rows.length}
            disabled={pending}
            index={index}
            key={row.node.id}
            onMove={(direction) =>
              void run("children", {
                type: "move_item",
                id: row.node.id,
                new_parent: parent.id,
                place: placeAfterMove(rows, index, direction),
              })
            }
            onOpen={() => onOpenItem(row.node.id)}
            row={row}
          />
        ))}
      </ul>
    );
  }

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <h3 className="font-medium text-sm">Child items</h3>
        {kind !== null ? (
          <Button onClick={() => setAdding(true)} size="xs" variant="outline">
            <PlusIcon />
            Add child
          </Button>
        ) : null}
      </div>
      {body}
      {errors.children ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {errors.children}
        </p>
      ) : null}
      {kind !== null ? (
        <CreateItemDialog
          initialKind={kind}
          initialParent={parent.id}
          onOpenChange={setAdding}
          open={adding}
          projectId={detail.project}
        />
      ) : null}
    </div>
  );
}
