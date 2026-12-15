import {
  type Active,
  type Announcements,
  closestCorners,
  type CollisionDetection,
  DndContext,
  type DragEndEvent,
  type DragMoveEvent,
  type DragOverEvent,
  type DragStartEvent,
  DragOverlay,
  type Over,
  PointerSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import { useSortable } from "@dnd-kit/sortable";
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Alert, AlertAction, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { ItemCard } from "@/features/items/card";
import { transitionAllowed } from "@/features/items/editors/status";
import { hasMarkers, MarkerBadges, useMarkersOf } from "@/features/markers/marker-badge";
import type { ItemMarkers } from "@/features/markers/use-item-markers";
import type {
  ItemRow_Serialize,
  LocalDate,
  PersonId,
  Person_Serialize,
  StatusCategory,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import { useReadOnly } from "@/lib/read-only";
import { arrayMove, type Between, type Following, type Move, neighbours } from "./drop";
import { type MoveOutcome, useMoveCard } from "./use-move-card";

/** What a card tells the drag: the item as the column shows it, and the column it is drawn in. */
type CardData = {
  type: "card";
  row: ItemRow_Serialize;
  status: StatusId;
  following: Following;
  /** The item's markers, which the lifted card draws: the overlay sits outside the columns' own reads. */
  markers: ItemMarkers | undefined;
};

/** What a column tells the drag: its status, the cards it shows in order and how to read the card after them. */
export type ColumnData = {
  type: "column";
  status: StatusId;
  ids: string[];
  following: Following;
};

/** The drop id of a column, which no item ID can be. */
export function columnDropId(status: StatusId) {
  return `column:${status}`;
}

type SortableData = { containerId: string; index: number; items: unknown[] };

const noop = () => {};

/** A sorting strategy that shifts nothing: the order of the column's items is what is drawn. */
export const NO_SHIFT = () => null;

type BoardDndValue = {
  /** The move the columns show: a drop that is being sent, or the card dragged into another column. */
  move: Move | null;
  /** Whether a card is being dragged. */
  dragging: boolean;
  /** Whether the card being dragged may be dropped into the column. */
  canDrop: (status: StatusId) => boolean;
  /** Whether the cards stay where they are: the workspace is read-only or a drop is being sent. */
  locked: boolean;
  /** Sends a card's move to the core as a drop does (the keyboard's moves go through it). */
  moveCard: (move: Move, between: Between | (() => Promise<Between>)) => Promise<MoveOutcome>;
};

const BoardDndContext = createContext<BoardDndValue>({
  move: null,
  dragging: false,
  canDrop: () => true,
  locked: true,
  moveCard: async () => ({ type: "busy" }),
});

export function useBoardDnd(): BoardDndValue {
  return useContext(BoardDndContext);
}

function cardOf(active: Active | Over): CardData | null {
  const data = active.data.current as CardData | ColumnData | undefined;
  return data?.type === "card" ? data : null;
}

/** The column an `over` belongs to, the cards it shows, and the card that is over (none for the column itself). */
function targetOf(
  over: Over,
): { status: StatusId; ids: string[]; following: Following; card: string | null } | null {
  const data = over.data.current as CardData | ColumnData | undefined;
  if (data?.type === "column") {
    return { status: data.status, ids: data.ids, following: data.following, card: null };
  }
  if (data?.type === "card") {
    const sortable = (over.data.current as { sortable?: SortableData }).sortable;
    return sortable
      ? {
          status: data.status,
          ids: sortable.items.map(String),
          following: data.following,
          card: String(over.id),
        }
      : null;
  }
  return null;
}


/**
 * Drag and drop for the board (open question Q18: `@dnd-kit/core` and `@dnd-kit/sortable`). The
 * columns and their cards register as drop targets and sortable items; the columns read what to
 * show from `useBoardDnd`.
 *
 * A card dragged into another column is shown there at once (`move`), and a drop is one command:
 * a reorder inside the column, or for another column a batch of the status change and the reorder
 * (`dropCommand`). The move stays shown until the columns have been read again; a refused one
 * puts the card back and shows the core's message. Columns the workflow's allow-list does not let
 * the card move into take no drop. Nothing can be dragged in a read-only workspace or while a
 * drop is being sent.
 */
export function BoardDnd({
  columns,
  people,
  today,
  transitions,
  onMoved,
  children,
}: {
  /** The statuses of the board's lanes, which tell the lifted card's category. */
  columns: readonly Status_Serialize[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  /** The local calendar day a due date is overdue before. */
  today: LocalDate;
  transitions: readonly (readonly [StatusId, StatusId])[] | null;
  /** Called once the core has moved a card to another column. */
  onMoved: (move: Move) => void;
  children: ReactNode;
}) {
  const readOnly = useReadOnly();
  const moving = useMoveCard(onMoved);
  // `send` is new on every render; the context holds one function that calls the latest.
  const send = useRef(moving.send);
  useEffect(() => {
    send.current = moving.send;
  });
  const moveCard = useCallback<BoardDndValue["moveCard"]>(
    (move, between) => send.current(move, between),
    [],
  );
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }));
  // The drag as the handlers see it, and as the columns draw it.
  const dragRef = useRef<Move | null>(null);
  const [drag, setDrag] = useState<Move | null>(null);
  const update = useCallback((next: Move | null) => {
    dragRef.current = next;
    setDrag(next);
  }, []);
  const from = drag?.from ?? null;
  const [liftedMarkers, setLiftedMarkers] = useState<ItemMarkers | undefined>(undefined);

  const canDrop = useCallback(
    (status: StatusId) => transitionAllowed(transitions, from, status),
    [transitions, from],
  );

  // The card goes where the nearest target is. Nothing is a target when that is a column the
  // card may not move into, so that a drop on it does not land in another one.
  const collisionDetection = useCallback<CollisionDetection>(
    (args) => {
      const found = closestCorners(args);
      const nearest = found[0];
      const container = nearest && args.droppableContainers.find((c) => c.id === nearest.id);
      const data = container?.data.current as CardData | ColumnData | undefined;
      return data && !canDrop(data.status) ? [] : found;
    },
    [canDrop],
  );

  function onDragStart({ active }: DragStartEvent) {
    const card = cardOf(active);
    if (card) {
      setLiftedMarkers(card.markers);
      update({ id: String(active.id), row: card.row, from: card.status, to: card.status, before: null });
    }
  }

  /**
   * Where the card is shown while it is over `over`. In the column it came from the sortable items
   * make room by themselves (`current` stays); in another column the card itself is put there, right
   * before the card under it, or right after it when the dragged card's centre is below that card's
   * centre, and the sortable items of that column do not shift (`NO_SHIFT`), so what is drawn is
   * the order of that column.
   */
  function placed(current: Move, active: Active, over: Over | null): Move {
    const target = over ? targetOf(over) : null;
    // Over nothing a card can be dropped on: it is back where it came from.
    if (!over || !target || target.status === current.from) {
      return current.to === current.from ? current : { ...current, to: current.from, before: null };
    }
    // Over its own place: it stays where it is shown.
    if (target.card === current.id) return current;
    const ids = target.ids.filter((id) => id !== current.id);
    let before: string | null = null;
    if (target.card !== null) {
      const translated = active.rect.current.translated;
      const below =
        translated !== null &&
        translated.top + translated.height / 2 > over.rect.top + over.rect.height / 2;
      before = below ? (ids[ids.indexOf(target.card) + 1] ?? null) : target.card;
    }
    return current.to === target.status && current.before === before
      ? current
      : { ...current, to: target.status, before };
  }

  function onDragOver({ active, over }: DragOverEvent) {
    const current = dragRef.current;
    if (!current) return;
    const next = placed(current, active, over);
    if (next !== current) update(next);
  }

  function onDragMove({ active, over }: DragMoveEvent) {
    onDragOver({ active, over } as DragOverEvent);
  }

  function onDragEnd({ active, over }: DragEndEvent) {
    const current = dragRef.current;
    update(null);
    const target = over ? targetOf(over) : null;
    if (!current || !target || target.status !== current.to) return;
    if (current.to !== current.from) {
      // What is sent is what was shown at release: the cards right above and below the dragged
      // card in the order the target column draws it.
      const at = target.ids.indexOf(current.id);
      if (at < 0) return;
      void moving.send(
        { ...current, before: target.ids[at + 1] ?? null },
        neighbours(target.ids, at, target.following),
      );
      return;
    }
    // In its own column the sortable items have made room: the card goes to the place of the card
    // it is over, and the cards shifted for it show the same order.
    const sortable = (active.data.current as { sortable?: SortableData } | undefined)?.sortable;
    const shown = sortable?.items.map(String) ?? [];
    const at = shown.indexOf(current.id);
    const landing = target.card === null ? shown.length - 1 : shown.indexOf(target.card);
    if (at < 0 || landing < 0 || landing === at) return;
    const ids = arrayMove(shown, at, landing);
    void moving.send(
      { ...current, before: ids[landing + 1] ?? null },
      neighbours(ids, landing, target.following),
    );
  }

  const move = moving.pending ?? (drag && drag.to !== drag.from ? drag : null);
  const value = useMemo<BoardDndValue>(
    () => ({
      move,
      dragging: drag !== null,
      canDrop,
      locked: readOnly || moving.pending !== null,
      moveCard,
    }),
    [move, drag, canDrop, readOnly, moving.pending, moveCard],
  );

  const announcements: Announcements = {
    onDragStart: ({ active }) => `Picked up ${cardOf(active)?.row.node.title ?? "the card"}.`,
    onDragOver: () => undefined,
    onDragEnd: ({ active }) => `Dropped ${cardOf(active)?.row.node.title ?? "the card"}.`,
    onDragCancel: ({ active }) => `Moving ${cardOf(active)?.row.node.title ?? "the card"} was cancelled.`,
  };

  return (
    <BoardDndContext.Provider value={value}>
      {moving.error === null ? null : (
        <Alert variant="error">
          <AlertDescription>
            <p>The card could not be moved.</p>
            <p>{moving.error}</p>
          </AlertDescription>
          <AlertAction>
            <Button onClick={moving.dismissError} size="xs" variant="outline">
              Dismiss
            </Button>
          </AlertAction>
        </Alert>
      )}
      <DndContext
        accessibility={{
          announcements,
          screenReaderInstructions: {
            draggable:
              "Cards are moved with the pointer. To move one with the keyboard, press Alt with the up or down arrow to move it within its column, or Alt with the left or right arrow to move it to the previous or next column.",
          },
        }}
        collisionDetection={collisionDetection}
        onDragCancel={() => update(null)}
        onDragEnd={onDragEnd}
        onDragMove={onDragMove}
        onDragOver={onDragOver}
        onDragStart={onDragStart}
        sensors={sensors}
      >
        {children}
        <DragOverlay dropAnimation={null}>
          {drag ? (
            <ItemCard
              badges={hasMarkers(liftedMarkers) ? <MarkerBadges markers={liftedMarkers} /> : undefined}
              category={columns.find((status) => status.id === drag.from)?.category ?? "todo"}
              lifted
              onOpen={noop}
              people={people}
              row={drag.row}
              today={today}
            />
          ) : null}
        </DragOverlay>
      </DndContext>
    </BoardDndContext.Provider>
  );
}

/**
 * A card a pointer can pick up and drop in a column, a sortable item of the column's
 * `SortableContext`. Where the card that is being dragged would land, a dashed outline of its
 * height stands in for it.
 */
export function SortableCard({
  row,
  status,
  following,
  category,
  people,
  today,
  onOpen,
}: {
  row: ItemRow_Serialize;
  status: StatusId;
  /** Reads the first card of the column that is not loaded. */
  following: Following;
  category: StatusCategory;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  today: LocalDate;
  onOpen: (id: string) => void;
}) {
  const { locked } = useBoardDnd();
  const markers = useMarkersOf(row.node.id);
  const readOnly = useReadOnly();
  const { setNodeRef, attributes, listeners, transform, transition, isDragging } = useSortable({
    id: row.node.id,
    data: { type: "card", row, status, following, markers } satisfies CardData,
    disabled: locked,
  });
  return (
    <div
      className={cn("relative", !locked && "cursor-grab")}
      data-item-id={row.node.id}
      data-slot="board-card"
      ref={setNodeRef}
      style={{
        transform: transform ? `translate3d(${transform.x}px, ${transform.y}px, 0)` : undefined,
        transition,
      }}
      {...listeners}
    >
      <div className={cn(isDragging && "invisible")}>
        <ItemCard
          badges={hasMarkers(markers) ? <MarkerBadges markers={markers} /> : undefined}
          category={category}
          // A read-only board refuses the moves the instruction names, so it points at nothing.
          describedBy={readOnly ? undefined : attributes["aria-describedby"]}
          onOpen={onOpen}
          people={people}
          row={row}
          today={today}
        />
      </div>
      {isDragging ? (
        <div
          aria-hidden
          className="absolute inset-0 rounded-card border border-card-border-hover border-dashed"
          data-slot="card-placeholder"
        />
      ) : null}
    </div>
  );
}
