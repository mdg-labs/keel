import { Card } from "@/components/ui/card";
import { Assignees } from "@/features/items/assignees";
import { PriorityBadge } from "@/features/items/priority";
import type { ItemRow_Serialize, LocalDate, PersonId, Person_Serialize } from "@/lib/bindings.gen";

const dateFormat = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeZone: "UTC",
});

/** A date-only value (open question Q11), shown as the calendar day it names in any time zone. */
function DueDate({ date }: { date: LocalDate }) {
  const parsed = new Date(`${date}T00:00:00Z`);
  return (
    <time dateTime={date}>{Number.isNaN(parsed.getTime()) ? date : dateFormat.format(parsed)}</time>
  );
}

/**
 * An item as a card: its key, title, priority, assignees and due date, the last three only when
 * set. The title is the button that opens the item; its click area is the whole card.
 */
export function ItemCard({
  row,
  people,
  onOpen,
}: {
  row: ItemRow_Serialize;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onOpen: (id: string) => void;
}) {
  const { node } = row;
  return (
    <Card className="gap-2 p-3 focus-within:ring-2 focus-within:ring-ring hover:bg-accent/40">
      <span className="font-mono text-muted-foreground text-xs">{node.key}</span>
      <button
        className="text-left font-medium text-sm outline-none after:absolute after:inset-0 after:rounded-2xl"
        onClick={() => onOpen(node.id)}
        type="button"
      >
        {node.title}
      </button>
      {node.priority || node.assignees.length > 0 || node.due_date ? (
        <div className="flex flex-wrap items-center gap-2 text-muted-foreground text-xs">
          {node.priority ? <PriorityBadge priority={node.priority} /> : null}
          {node.due_date ? <DueDate date={node.due_date} /> : null}
          {node.assignees.length > 0 ? (
            <span className="ms-auto">
              <Assignees ids={node.assignees} people={people} />
            </span>
          ) : null}
        </div>
      ) : null}
    </Card>
  );
}
