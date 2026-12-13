import { Link } from "@tanstack/react-router";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import type { ChangedEntity, DroppedValue, NodeId, ValueDropReason } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";

/** What the core says a type change cleared: the dropped values among what a command changed. */
export function droppedValuesOf(changed: readonly ChangedEntity[]): DroppedValue[] {
  return changed.flatMap((entity) => (entity.type === "dropped_value" ? [entity.id] : []));
}

/** The reasons of the core's conversion table, in the order the report lists them. */
const REASONS: readonly { reason: ValueDropReason; label: string }[] = [
  { reason: "not_convertible", label: "The new type has no counterpart for the value" },
  { reason: "unparseable", label: "The text does not read as a value of the new type" },
  { reason: "no_matching_option", label: "The text names no option of the field" },
  { reason: "unknown_option", label: "The value names an option the field does not have" },
  { reason: "nothing_to_keep", label: "The value was empty" },
  { reason: "not_of_source_type", label: "The stored value was not valid for the old type" },
];

/** One cleared value: its item's key and title, read with `get_item`, linked to its panel. */
function DroppedItem({ itemId }: { itemId: NodeId }) {
  const item = useCoreQuery({ type: "get_item", id: itemId, include_deleted: true }, "item");

  if (item.isPending) {
    return <Skeleton aria-label="Loading the item" className="h-5 w-48" role="status" />;
  }
  if (item.error) {
    return (
      <span className="flex items-center gap-2">
        <span className="text-muted-foreground">Item {itemId}</span>
        <span className="text-destructive-foreground" role="alert">
          could not be read: {item.error.message}
        </span>
        <Button onClick={() => void item.refetch()} size="xs" type="button" variant="outline">
          Try again
        </Button>
      </span>
    );
  }
  if (item.data === null) {
    return <span className="text-muted-foreground">Item {itemId} no longer exists</span>;
  }
  const { node, project } = item.data;
  const label = (
    <>
      <span className="font-medium">{node.key}</span> {node.title}
    </>
  );
  // The detail panel opens live items only, so a deleted item is named and not linked.
  if (node.tombstone) {
    return (
      <span className="text-muted-foreground">
        {label} (deleted)
      </span>
    );
  }
  return (
    <Link
      className="underline-offset-4 hover:underline"
      params={{ projectId: project }}
      search={{ item: node.id }}
      to="/projects/$projectId/list"
    >
      {label}
    </Link>
  );
}

/**
 * The values a type change cleared, grouped by the reason, each with the key and title of its
 * item and a link to the item's detail panel. The list scrolls inside its own bounded region.
 */
export function DroppedValuesReport({ dropped }: { dropped: readonly DroppedValue[] }) {
  return (
    <div
      aria-label="Cleared values"
      className="flex max-h-72 flex-col gap-4 overflow-y-auto"
      role="region"
      // A scrolling region has to be reachable by keyboard.
      tabIndex={0}
    >
      {REASONS.map(({ reason, label }) => {
        const group = dropped.filter((value) => value.reason === reason);
        if (group.length === 0) return null;
        return (
          <section aria-label={label} className="flex flex-col gap-1" key={reason}>
            <h3 className="font-medium text-sm">
              {label} ({group.length})
            </h3>
            <ul className="flex flex-col gap-1 text-sm">
              {group.map((value) => (
                <li key={value.item}>
                  <DroppedItem itemId={value.item} />
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
