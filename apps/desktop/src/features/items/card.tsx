import { CalendarCheckIcon } from "lucide-react";
import type { ReactNode } from "react";
import { AvatarStack, Chip, ItemKey, PriorityMark } from "@/components/marks";
import { DELETED_PERSON } from "@/features/items/assignees";
import type {
  ItemRow_Serialize,
  LocalDate,
  PersonId,
  Person_Serialize,
  StatusCategory,
} from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";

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
 * An item as a card (docs/design.md section 6.4): its key and assignees, then its title, then its
 * priority and due date when set, and `badges` at the end of that line. The title is the button that opens the item; its click area is
 * the whole card. A card in a done `category` is dimmed with muted colours for its title, avatars,
 * priority mark and due date, which keep their contrast, never with an opacity,
 * and a due date before `today` is overdue unless the item is done. `lifted` draws the card as
 * the one in the hand of a drag.
 */
export function ItemCard({
  row,
  people,
  category,
  today,
  lifted = false,
  describedBy,
  badges,
  onOpen,
}: {
  row: ItemRow_Serialize;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  category: StatusCategory;
  today: LocalDate;
  lifted?: boolean;
  /** The id of the element that describes the card; the title button, the card's focus target, points at it. */
  describedBy?: string;
  /** The item's marker badge, drawn at the end of the card's line of marks and chips; nothing when absent. */
  badges?: ReactNode;
  onOpen: (id: string) => void;
}) {
  const { node } = row;
  const done = category === "done";
  const overdue = node.due_date !== null && node.due_date < today && !done;
  return (
    <div
      className={cn(
        "relative flex flex-col gap-1.5 rounded-card border border-card-border bg-card p-3 text-card-foreground shadow-xs/5 transition-colors duration-(--motion-fast) hover:border-card-border-hover has-focus-visible:ring-2 has-focus-visible:ring-ring",
        lifted && "rotate-2 cursor-grabbing shadow-lg/5 motion-reduce:rotate-0",
      )}
      data-done={done || undefined}
      data-slot="item-card"
    >
      <div className="flex items-center justify-between gap-2">
        <ItemKey>{node.key}</ItemKey>
        <AvatarStack
          muted={done}
          people={node.assignees.map((id) => {
            const person = people.get(id);
            return person && !person.tombstone
              ? { id, name: person.display_name }
              : { id, name: DELETED_PERSON, initials: "?" };
          })}
        />
      </div>
      <button
        aria-describedby={describedBy}
        className={cn(
          "break-words text-left font-medium text-ui outline-none after:absolute after:inset-0 after:rounded-card",
          done && "text-muted-foreground",
        )}
        onClick={() => onOpen(node.id)}
        type="button"
      >
        <span className="line-clamp-3">{node.title}</span>
      </button>
      {node.priority || node.due_date || badges ? (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          {node.priority || node.due_date ? (
            <div className="flex items-center gap-2">
              {node.priority ? <PriorityMark muted={done} priority={node.priority} /> : null}
              {node.due_date ? (
                <Chip
                  className={done ? "text-muted-foreground [&_svg]:text-muted-foreground" : undefined}
                  icon={<CalendarCheckIcon />}
                  overdue={overdue}
                >
                  <DueDate date={node.due_date} />
                </Chip>
              ) : null}
            </div>
          ) : null}
          {badges ? <div className="ml-auto">{badges}</div> : null}
        </div>
      ) : null}
    </div>
  );
}
