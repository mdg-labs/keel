import {
  type Announcements,
  closestCenter,
  DndContext,
  type DragEndEvent,
  KeyboardSensor,
  type Modifier,
  PointerSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { useMemo } from "react";
import { arrayMove, type Following, neighbours } from "@/features/board/dnd/drop";
import type {
  Filter_Deserialize,
  ItemRow_Serialize,
  Query_Deserialize,
  SortSpec_Deserialize,
} from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import type { CellContext } from "../columns";
import { ListRow } from "../list-row";
import { DragHandle } from "./drag-handle";
import { applyReorder, type useReorder } from "./use-reorder";

const verticalOnly: Modifier = ({ transform }) => ({ ...transform, x: 0 });

const titleOf = (rows: readonly ItemRow_Serialize[], id: string | number) =>
  rows.find((row) => row.node.id === id)?.node.title ?? "the row";

/** One row of the list that a pointer or the keyboard can pick up by its handle and drop in another place. */
function SortableRow({
  row,
  context,
  selected,
  locked,
  onOpenItem,
}: {
  row: ItemRow_Serialize;
  context: CellContext;
  selected: boolean;
  locked: boolean;
  onOpenItem: (id: string) => void;
}) {
  const { setNodeRef, setActivatorNodeRef, attributes, listeners, transform, isDragging } =
    useSortable({ id: row.node.id, disabled: locked, transition: null });
  return (
    <div
      className={cn(isDragging && "relative z-30 bg-background shadow-lg")}
      data-slot="sortable-row"
      ref={setNodeRef}
      style={{
        transform: transform ? `translate3d(0, ${transform.y}px, 0)` : undefined,
      }}
    >
      <ListRow
        context={context}
        handle={
          <DragHandle
            activatorRef={setActivatorNodeRef}
            attributes={attributes}
            disabled={locked}
            label={`Drag to reorder ${row.node.key}`}
            listeners={listeners}
          />
        }
        onOpenItem={onOpenItem}
        row={row}
        selected={selected}
      />
    </div>
  );
}

/**
 * The rows of a list in manual order, each with a drag handle (open question Q18:
 * `@dnd-kit/core` and `@dnd-kit/sortable`). A drop sends one `ReorderItem` naming the two rows
 * that are shown next to the dropped one: ranks belong to the whole project, so that puts the row
 * between them whatever the filter hides in between. At the end of the loaded rows of a list that
 * has more, the row below is the first one that is not loaded (`following`), since a rank put after
 * the last loaded row alone could end up behind the rows that follow it. The row is shown where it
 * was dropped until the list has been read again; a refusal puts it back (the caller shows the
 * message). Nothing can be dragged in a read-only workspace or while a drop is being sent.
 */
export function SortableRows({
  rows,
  filter,
  sort,
  loaded,
  hasMore,
  reorder,
  context,
  openItem,
  onOpenItem,
}: {
  rows: readonly ItemRow_Serialize[];
  /** What the rows were read with, to read the first row that is not loaded. */
  filter: Filter_Deserialize;
  sort: readonly SortSpec_Deserialize[];
  /** How many rows the loaded pages hold, and whether the list has more. */
  loaded: number;
  hasMore: boolean;
  reorder: ReturnType<typeof useReorder>;
  context: CellContext;
  openItem?: string;
  onOpenItem: (id: string) => void;
}) {
  const readOnly = useReadOnly();
  const locked = readOnly || reorder.pending !== null;
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const shown = useMemo(() => applyReorder(rows, reorder.pending), [rows, reorder.pending]);
  const ids = useMemo(() => shown.map((row) => row.node.id), [shown]);

  const following: Following = hasMore
    ? async () => {
        const question: Query_Deserialize = {
          type: "items",
          filter,
          sort: [...sort],
          page: { limit: 1, offset: loaded },
        };
        return (await ask(question, "items")).rows[0]?.node.id ?? null;
      }
    : null;

  function onDragEnd({ active, over }: DragEndEvent) {
    if (!over || active.id === over.id) return;
    const from = ids.indexOf(String(active.id));
    const to = ids.indexOf(String(over.id));
    if (from < 0 || to < 0) return;
    const moved = arrayMove(ids, from, to);
    void reorder.send(
      { id: String(active.id), before: moved[to + 1] ?? null },
      neighbours(moved, to, following),
    );
  }

  const announcements: Announcements = {
    onDragStart: ({ active }) => `Picked up ${titleOf(shown, active.id)}.`,
    onDragOver: ({ active, over }) =>
      over ? `${titleOf(shown, active.id)} is over ${titleOf(shown, over.id)}.` : undefined,
    onDragEnd: ({ active }) => `Dropped ${titleOf(shown, active.id)}.`,
    onDragCancel: ({ active }) => `Moving ${titleOf(shown, active.id)} was cancelled.`,
  };

  return (
    <DndContext
      accessibility={{
        announcements,
        screenReaderInstructions: {
          draggable:
            "To pick up a row, press space or enter on its handle. Move it with the up and down arrow keys, drop it with space or enter, and cancel with escape.",
        },
      }}
      collisionDetection={closestCenter}
      modifiers={[verticalOnly]}
      onDragEnd={onDragEnd}
      sensors={sensors}
    >
      <SortableContext items={ids} strategy={verticalListSortingStrategy}>
        {shown.map((row) => (
          <SortableRow
            context={context}
            key={row.node.id}
            locked={locked}
            onOpenItem={onOpenItem}
            row={row}
            selected={row.node.id === openItem}
          />
        ))}
      </SortableContext>
    </DndContext>
  );
}
