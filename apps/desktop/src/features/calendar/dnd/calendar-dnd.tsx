import {
  type Announcements,
  DndContext,
  DragOverlay,
  type DragStartEvent,
  PointerSensor,
  useDraggable,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  type ComponentProps,
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ItemRow_Serialize, LocalDate, Status_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { daysBetween, type Segment } from "../calendar-days";
import { ItemChip } from "../item-chip";
import { type Change, changeOf, type Gesture } from "./drop";
import type { Outcome, Pending } from "./use-reschedule";

/** What a draggable tells the drag: what it does to the item, the item as the chip shows it, and its status. */
type DragData = {
  type: "move" | "start" | "due";
  row: ItemRow_Serialize;
  status: Status_Serialize | undefined;
};

/** The drag under way: what it is, the day the item was picked up on (a move) and the day under the pointer. */
type Drag = DragData & { origin: LocalDate | null; over: LocalDate | null };

type CalendarDndValue = {
  /** Whether the workspace is read-only: chips have no handles and cannot be dragged. */
  readOnly: boolean;
  /** Whether nothing can be dragged: the workspace is read-only, or a change is being sent or has not been read back. */
  locked: boolean;
  /** The day under the pointer during a drag, which is outlined. */
  over: LocalDate | null;
};

const CalendarDndContext = createContext<CalendarDndValue>({ readOnly: true, locked: true, over: null });

export function useCalendarDnd(): CalendarDndValue {
  return useContext(CalendarDndContext);
}

/** A day cell of the calendar (`WeekRow`). */
const DAY = "[data-slot=calendar-day]";

/**
 * The day under a point of the window. The chips that lie over other days' cells do not count:
 * the cells themselves are looked for among everything at the point, so that a bar is dropped on
 * the day of the cell under the pointer, not on the cell the bar is drawn in.
 */
function dayAt(x: number, y: number): LocalDate | null {
  for (const element of document.elementsFromPoint(x, y)) {
    if (element.matches(DAY)) return (element as HTMLElement).dataset.day ?? null;
  }
  return null;
}

type Point = { x: number; y: number };

/** Where the pointer went down, in the window. */
function pointerDownAt(activator: Event | null): Point {
  const { clientX = 0, clientY = 0 } = (activator ?? {}) as Partial<PointerEvent>;
  return { x: clientX, y: clientY };
}

/**
 * Drag and drop for the calendar (docs/design.md section 6.11; Q19: `@dnd-kit/core`). A chip is
 * picked up and put on another day, which moves its dates by the days between where it was picked
 * up and where it is put down; the handle at either end of a span puts that date on the day it is
 * put down on. The day under the pointer is outlined while it is dragged (`useCalendarDnd`), and a
 * drop on nothing, on the day it was picked up on, or after Esc sends nothing. A drop is one
 * `UpdateItem` (`send`), whose item is read again as the core last answered it, in case it
 * changed during the drag. Nothing can be dragged in a read-only workspace, while a change is being
 * sent, or while the items drawn are unconfirmed: the reads that failed after a change have not been
 * answered since.
 */
export function CalendarDnd({
  pending,
  unconfirmed,
  rowOf,
  send,
  today,
  children,
}: {
  /** The change that is on its way, if any. */
  pending: Pending | null;
  /** Whether what is drawn may be older than the core's answer to the last change. */
  unconfirmed: boolean;
  /** The item as the core last answered it. */
  rowOf: (id: string) => ItemRow_Serialize | undefined;
  send: (change: Change) => Promise<Outcome>;
  /** The local calendar day a due date is overdue before. */
  today: LocalDate;
  children: ReactNode;
}) {
  const readOnly = useReadOnly();
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }));
  // The drag as the handlers see it, and as the cells draw it.
  const dragRef = useRef<Drag | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const update = (next: Drag | null) => {
    dragRef.current = next;
    setDrag(next);
  };

  // The pointer's own place in the window while a drag lasts. The library's delta also counts what
  // the calendar scrolled, so the day under the pointer is looked for at the pointer, not at the
  // place the press began moved by the delta.
  const pointer = useRef<Point | null>(null);
  const untrack = useRef<(() => void) | null>(null);

  function track(from: Point) {
    untrack.current?.();
    pointer.current = from;
    const retarget = () => {
      const current = dragRef.current;
      const at = pointer.current;
      if (!current || !at) return;
      const over = dayAt(at.x, at.y);
      if (over !== current.over) update({ ...current, over });
    };
    const onPointer = (event: PointerEvent) => {
      pointer.current = { x: event.clientX, y: event.clientY };
      retarget();
    };
    // A scroll moves the days under a pointer that stays where it is.
    window.addEventListener("pointermove", onPointer, true);
    window.addEventListener("pointerup", onPointer, true);
    window.addEventListener("scroll", retarget, true);
    untrack.current = () => {
      window.removeEventListener("pointermove", onPointer, true);
      window.removeEventListener("pointerup", onPointer, true);
      window.removeEventListener("scroll", retarget, true);
      untrack.current = null;
    };
  }

  useEffect(() => () => untrack.current?.(), []);

  function onDragStart({ active, activatorEvent }: DragStartEvent) {
    const data = active.data.current as DragData | undefined;
    if (!data) return;
    const at = pointerDownAt(activatorEvent);
    track(at);
    const origin = dayAt(at.x, at.y);
    update({ ...data, origin, over: origin });
  }

  function onDragMove() {
    const current = dragRef.current;
    const at = pointer.current;
    if (!current || !at) return;
    const over = dayAt(at.x, at.y);
    if (over !== current.over) update({ ...current, over });
  }

  function onDragEnd() {
    const current = dragRef.current;
    const at = pointer.current;
    untrack.current?.();
    update(null);
    if (!current || !at) return;
    const over = dayAt(at.x, at.y);
    if (over === null) return;
    let gesture: Gesture;
    if (current.type === "move") {
      if (current.origin === null) return;
      gesture = { type: "move", by: daysBetween(current.origin, over) };
    } else {
      gesture = { type: current.type, to: over };
    }
    // The item as the core has it now; the one picked up when it is gone, so that the core says why it is refused.
    const change = changeOf(rowOf(current.row.node.id) ?? current.row, gesture);
    if (change) void send(change);
  }

  const lifted = drag?.type === "move" ? drag : null;
  const value = useMemo<CalendarDndValue>(
    () => ({ readOnly, locked: readOnly || pending !== null || unconfirmed, over: drag?.over ?? null }),
    [readOnly, pending, unconfirmed, drag?.over],
  );

  const named = (data: DragData | undefined) => data?.row.node.title ?? "the item";
  const announcements: Announcements = {
    onDragStart: ({ active }) => `Picked up ${named(active.data.current as DragData | undefined)}.`,
    onDragOver: () => undefined,
    onDragEnd: ({ active }) => `Dropped ${named(active.data.current as DragData | undefined)}.`,
    onDragCancel: ({ active }) =>
      `Moving ${named(active.data.current as DragData | undefined)} was cancelled.`,
  };

  return (
    <CalendarDndContext.Provider value={value}>
      <DndContext
        accessibility={{
          announcements,
          screenReaderInstructions: {
            draggable:
              "Items are moved with the pointer. To move one with the keyboard, press Alt with the left or right arrow to move it a day, or with the up or down arrow to move it a week. Press Alt and Shift with the left or right arrow to move its due date.",
          },
        }}
        onDragCancel={() => {
          untrack.current?.();
          update(null);
        }}
        onDragEnd={onDragEnd}
        onDragMove={onDragMove}
        onDragStart={onDragStart}
        sensors={sensors}
      >
        {children}
        <DragOverlay dropAnimation={null}>
          {lifted ? (
            <div aria-hidden className="w-full" data-slot="calendar-lifted-chip">
              <ItemChip className="w-full" lifted row={lifted.row} status={lifted.status} tabIndex={-1} today={today} />
            </div>
          ) : null}
        </DragOverlay>
      </DndContext>
    </CalendarDndContext.Provider>
  );
}

/**
 * One end of a span to drag: 6 px wide over the chip's end, with the `ew-resize` cursor, shown
 * when the chip is hovered or has the keyboard focus. It is for the pointer only: the keys of the
 * chip change the dates, so it is not in the tab order and not named.
 */
function Handle({
  edge,
  id,
  row,
  status,
}: {
  edge: "start" | "due";
  id: string;
  row: ItemRow_Serialize;
  status: Status_Serialize | undefined;
}) {
  const { locked } = useCalendarDnd();
  const { setNodeRef, listeners, isDragging } = useDraggable({
    id,
    data: { type: edge, row, status } satisfies DragData,
    disabled: locked,
  });
  return (
    <span
      aria-hidden
      className={cn(
        "absolute inset-y-0 z-10 flex w-1.5 cursor-ew-resize items-center justify-center opacity-0 transition-opacity duration-(--motion-fast) group-hover/chip:opacity-100 group-focus-visible/chip:opacity-100",
        edge === "start" ? "start-0" : "end-0",
        isDragging && "opacity-100",
      )}
      data-edge={edge}
      data-slot="calendar-chip-handle"
      ref={setNodeRef}
      {...listeners}
    >
      <span className="h-3 w-0.5 rounded-full bg-muted-foreground" />
    </span>
  );
}

/**
 * A chip that a pointer can pick up and put on another day (`CalendarDnd`), and, when its item is
 * a span, drag by either end that the chip shows: the end of a bar that goes on in another week
 * has none. While it is dragged a dashed outline of its place stays. `day` is the day cell the
 * chip is drawn in, which makes its ID unique among the chips of a bar that breaks over weeks.
 */
export function DraggableChip({
  segment,
  day,
  ...chip
}: Omit<ComponentProps<typeof ItemChip>, "row" | "continuesBefore" | "continuesAfter" | "status"> & {
  segment: Segment;
  day: LocalDate;
  status: Status_Serialize | undefined;
}) {
  const { readOnly, locked } = useCalendarDnd();
  const { row } = segment.placed;
  const { node } = row;
  const { setNodeRef, listeners, attributes, isDragging } = useDraggable({
    id: `move:${node.id}:${day}`,
    data: { type: "move", row, status: chip.status } satisfies DragData,
    disabled: locked,
  });
  const span = node.start_date !== null && node.due_date !== null && node.start_date <= node.due_date;
  return (
    <ItemChip
      {...chip}
      // A read-only calendar refuses the moves the instruction names, so it points at nothing.
      aria-describedby={readOnly ? undefined : attributes["aria-describedby"]}
      continuesAfter={segment.continuesAfter}
      continuesBefore={segment.continuesBefore}
      dragging={isDragging}
      handles={
        readOnly || !span ? null : (
          <>
            {segment.continuesBefore ? null : (
              <Handle edge="start" id={`start:${node.id}`} row={row} status={chip.status} />
            )}
            {segment.continuesAfter ? null : (
              <Handle edge="due" id={`due:${node.id}`} row={row} status={chip.status} />
            )}
          </>
        )
      }
      ref={setNodeRef}
      row={row}
      {...listeners}
    />
  );
}
