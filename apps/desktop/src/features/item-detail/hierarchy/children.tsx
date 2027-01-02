import { ArrowDownIcon, ArrowUpIcon } from "lucide-react";
import { useState } from "react";
import { AvatarStack, ItemKey, KindIcon, StatusMark } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { childKind, ITEM_KINDS } from "@/features/items/allowed-parents";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { personName } from "@/features/items/editors/assignees";
import { Delayed, ErrorState } from "@/features/shell/states";
import type {
  ItemDetail_Serialize,
  ItemRow_Serialize,
  NodeId,
  PersonId,
  Person_Serialize,
  Place,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { PanelSection, PanelSectionAdd } from "../panel-section";
import { WithTooltip } from "../property-row";
import { useDetailLookups } from "../use-detail-lookups";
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

/** What a row shows of a status that is not found (the lookups are still loading). */
function NoStatusMark() {
  return <span aria-hidden className="size-3.5 shrink-0" />;
}

/** The row opening the item is the whole row: the button's `after` covers it, the rest sits above. */
const OPEN_ROW =
  "flex h-8 min-w-0 flex-1 cursor-pointer items-center gap-2 text-left text-ui outline-none after:absolute after:inset-0";

function ChildRow({
  row,
  index,
  count,
  disabled,
  status,
  people,
  onOpen,
  onMove,
}: {
  row: ItemRow_Serialize;
  index: number;
  count: number;
  disabled: boolean;
  status: Status_Serialize | undefined;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onOpen: () => void;
  onMove: (direction: -1 | 1) => void;
}) {
  const { node } = row;
  return (
    <li
      className="group/row relative flex h-8 items-center gap-2 px-2 hover:bg-accent has-[[data-slot=sub-item-open]:focus-visible]:ring-2 has-[[data-slot=sub-item-open]:focus-visible]:ring-brand-ring has-[[data-slot=sub-item-open]:focus-visible]:ring-inset"
      data-slot="sub-item"
    >
      {status ? (
        <StatusMark category={status.category} color={status.color} label={status.name} />
      ) : (
        <NoStatusMark />
      )}
      <button
        aria-label={`${kindLabel(node.kind)} ${node.key} ${node.title}`}
        className={OPEN_ROW}
        data-slot="sub-item-open"
        onClick={onOpen}
        type="button"
      >
        <ItemKey>{node.key}</ItemKey>
        {node.kind === "project" ? null : (
          <span aria-hidden className="inline-flex shrink-0">
            <KindIcon kind={node.kind} />
          </span>
        )}
        <span className="truncate" title={node.title}>
          {node.title}
        </span>
      </button>
      <span className="pointer-events-none relative flex shrink-0 items-center">
        <AvatarStack
          people={node.assignees.map((id) => {
            const person = people.get(id);
            return {
              id,
              name: personName(person),
              initials: person && !person.tombstone ? undefined : "?",
            };
          })}
        />
      </span>
      <span className="relative flex shrink-0 items-center opacity-0 transition-opacity duration-120 focus-within:opacity-100 group-hover/row:opacity-100">
        <WithTooltip label="Move up">
          <Button
            aria-label={`Move ${node.key} up`}
            disabled={disabled || index === 0}
            onClick={() => onMove(-1)}
            size="icon-xs"
            variant="ghost"
          >
            <ArrowUpIcon />
          </Button>
        </WithTooltip>
        <WithTooltip label="Move down">
          <Button
            aria-label={`Move ${node.key} down`}
            disabled={disabled || index === count - 1}
            onClick={() => onMove(1)}
            size="icon-xs"
            variant="ghost"
          >
            <ArrowDownIcon />
          </Button>
        </WithTooltip>
      </span>
    </li>
  );
}

/**
 * The items under an item, in the tree's order, as rows under a "Sub-items" section header that
 * says how many of them are done: each opens in the panel and moves up or down among its siblings,
 * and the header's add action opens the create dialog for the kind of item the hierarchy allows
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
  const { statuses, people, loaded } = useDetailLookups(detail.project);
  const { run, errors, pending } = useItemEdits();
  const readOnly = useReadOnly();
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
      <Delayed>
        <div aria-label="Loading child items" className="flex flex-col" role="status">
          <Skeleton className="my-1 h-6 w-full" />
          <Skeleton className="my-1 h-6 w-full" />
        </div>
      </Delayed>
    );
  } else if (children.data.rows.length > 0) {
    const rows = children.data.rows;
    body = (
      <ul className="flex flex-col divide-y">
        {rows.map((row, index) => (
          <ChildRow
            count={rows.length}
            disabled={pending || readOnly}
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
            people={people}
            row={row}
            status={statuses.find((candidate) => candidate.id === row.shown_status)}
          />
        ))}
      </ul>
    );
  }

  // Which status is done is known only from the workflow, so nothing is counted before it is read.
  let progress: string | undefined;
  if (loaded && children.isSuccess && children.data.rows.length > 0) {
    const done = children.data.rows.filter(
      (row) => statuses.find((candidate) => candidate.id === row.shown_status)?.category === "done",
    ).length;
    progress = `${done} of ${children.data.rows.length} done`;
  }

  return (
    <PanelSection
      action={
        kind !== null ? (
          <PanelSectionAdd disabled={readOnly} label="Add child" onClick={() => setAdding(true)} />
        ) : null
      }
      count={progress}
      title="Sub-items"
    >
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
    </PanelSection>
  );
}
