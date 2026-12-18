import { TriangleAlertIcon, XIcon } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Count, ItemKey, StatusMark } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type {
  DependencyId,
  ItemDetail_Serialize,
  NodeId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { PanelSection, PanelSectionAdd } from "../panel-section";
import { WithTooltip } from "../property-row";
import { useDetailLookups } from "../use-detail-lookups";
import { DependencyPicker } from "./dependency-picker";
import {
  type DependencyEntry,
  entriesOf,
  otherOf,
  type Side,
  useDependencyCommands,
  useProjectDependencies,
  violationReason,
} from "./use-dependencies";

/** How the section opens the item at the other end of a dependency. */
export type DependenciesActions = {
  onOpenItem: (id: NodeId) => void;
};

const GROUP_NAMES: Record<Side, string> = { depends_on: "Depends on", blocks: "Blocks" };

/** What a row shows of a status that is not found (the lookups are still loading, or the item has none). */
function NoStatusMark() {
  return <span aria-hidden className="size-3.5 shrink-0" />;
}

/** The row opening the item is the whole row: the button's `after` covers it, the rest sits above. */
const OPEN_ROW =
  "flex h-8 min-w-0 flex-1 cursor-pointer items-center gap-2 text-left text-ui outline-none after:absolute after:inset-0";

function DependencyRow({
  entry,
  disabled,
  statuses,
  onOpen,
  onRemove,
}: {
  entry: DependencyEntry;
  disabled: boolean;
  statuses: readonly Status_Serialize[];
  onOpen: (id: NodeId) => void;
  onRemove: (entry: DependencyEntry) => void;
}) {
  const other = otherOf(entry);
  const violated = entry.state === "violated";
  const reason = violationReason(entry);
  const group = GROUP_NAMES[entry.side];
  const status = statuses.find((candidate) => candidate.id === other?.status);

  const open = other ? (
    <button
      aria-label={`${group} ${other.key} ${other.title}${violated ? `, ${reason}` : ""}`}
      className={OPEN_ROW}
      data-slot="dependency-open"
      onClick={() => onOpen(other.id)}
      type="button"
    >
      <span className="flex shrink-0 items-center gap-1">
        <ItemKey>{other.key}</ItemKey>
        {violated ? (
          <TriangleAlertIcon aria-hidden className="size-3 shrink-0 text-destructive" data-slot="dependency-violated" />
        ) : null}
      </span>
      <span className="truncate" title={other.title}>
        {other.title}
      </span>
    </button>
  ) : (
    <span className="flex h-8 min-w-0 flex-1 items-center text-muted-foreground text-ui" data-slot="dependency-unavailable">
      Item not available
    </span>
  );

  return (
    <li
      className="group/row relative flex h-8 items-center gap-2 px-2 hover:bg-accent has-[[data-slot=dependency-open]:focus-visible]:ring-2 has-[[data-slot=dependency-open]:focus-visible]:ring-brand-ring has-[[data-slot=dependency-open]:focus-visible]:ring-inset"
      data-dependency-id={entry.id}
      data-slot="dependency"
      data-state={entry.state}
      onKeyDown={(event) => {
        if (event.key !== "Delete" || event.repeat || event.defaultPrevented) return;
        if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
        event.preventDefault();
        if (!disabled) onRemove(entry);
      }}
    >
      {status ? (
        <StatusMark category={status.category} color={status.color} label={status.name} />
      ) : (
        <NoStatusMark />
      )}
      {other && violated ? <WithTooltip label={reason}>{open}</WithTooltip> : open}
      <span className="relative flex shrink-0 items-center opacity-0 transition-opacity duration-120 focus-within:opacity-100 group-hover/row:opacity-100">
        <WithTooltip label="Remove dependency">
          <Button
            aria-label={`Remove ${other?.key ?? "unavailable item"} from ${group}`}
            disabled={disabled}
            onClick={() => onRemove(entry)}
            size="icon-xs"
            variant="ghost"
          >
            <XIcon />
          </Button>
        </WithTooltip>
      </span>
    </li>
  );
}

function Group({
  side,
  entries,
  children,
}: {
  side: Side;
  entries: readonly DependencyEntry[];
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col" data-slot="dependency-group" data-side={side}>
      <h4 className="flex h-6 items-baseline gap-1.5 px-2 font-medium text-muted-foreground text-xs">
        {GROUP_NAMES[side]}
        <Count>{entries.length}</Count>
      </h4>
      {entries.length === 0 ? <p className="px-2 py-1 text-muted-foreground text-ui">None</p> : children}
    </div>
  );
}

/** Where the focus goes once a removed row is gone: the row after it, else the one before it, else the add action. */
type Refocus = { gone: DependencyId; next: DependencyId | null };

/**
 * The finish-to-start dependencies of an epic, a task or a subtask, as two groups of rows under a
 * "Dependencies" section header: what the item depends on, and what it blocks, each with the other
 * item's status mark, key and title. A violated dependency (the successor starts on or before the
 * day the predecessor is due) carries a warning icon in `--destructive` with the reason in a
 * tooltip. A row opens its item; the remove action of a row, or Delete on a focused row, runs
 * `RemoveDependency` and the toast offers Undo; the header's add action opens a picker for the
 * item on the other end and runs `AddDependency`. A refusal of the core is a toast and changes
 * nothing. It is read-only in a read-only workspace.
 */
export function ItemDependencies({
  detail,
  onOpenItem,
}: { detail: ItemDetail_Serialize } & DependenciesActions) {
  const { node, project } = detail;
  const list = useProjectDependencies(project);
  const { statuses } = useDetailLookups(project);
  const commands = useDependencyCommands();
  const readOnly = useReadOnly();
  const [adding, setAdding] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const refocus = useRef<Refocus | null>(null);

  const { dependsOn, blocks } = entriesOf(list.data?.dependencies ?? [], node.id);
  const all = [...dependsOn, ...blocks];

  const addAction = () => root.current?.querySelector<HTMLElement>("[data-slot=panel-section-header] button");

  // A removed row takes the focus with it: it moves on to a neighbour once the row is gone.
  useEffect(() => {
    const wanted = refocus.current;
    if (wanted === null || all.some((entry) => entry.id === wanted.gone)) return;
    refocus.current = null;
    const next = wanted.next
      ? root.current?.querySelector<HTMLElement>(`[data-dependency-id="${wanted.next}"] [data-slot=dependency-open]`)
      : null;
    (next ?? addAction())?.focus();
  });

  async function remove(entry: DependencyEntry) {
    if (commands.pending) return;
    const ids = [...(root.current?.querySelectorAll<HTMLElement>("[data-slot=dependency]") ?? [])].map(
      (row) => row.dataset.dependencyId as DependencyId,
    );
    const at = ids.indexOf(entry.id);
    refocus.current = { gone: entry.id, next: ids[at + 1] ?? ids[at - 1] ?? null };
    if (!(await commands.remove(entry))) refocus.current = null;
  }

  async function choose(side: Side, other: NodeId) {
    setAdding(false);
    addAction()?.focus();
    await (side === "depends_on" ? commands.add(other, node.id) : commands.add(node.id, other));
  }

  let body: ReactNode;
  if (list.isError) {
    body = (
      <ErrorState
        error={list.error}
        onRetry={() => void list.refetch()}
        title="The dependencies could not be loaded"
      />
    );
  } else if (list.isPending) {
    body = (
      <Delayed>
        <div aria-label="Loading dependencies" className="flex flex-col" role="status">
          <Skeleton className="my-1 h-6 w-full" />
          <Skeleton className="my-1 h-6 w-full" />
        </div>
      </Delayed>
    );
  } else if (all.length === 0) {
    body = <p className="px-2 py-1 text-muted-foreground text-ui">No dependencies</p>;
  } else {
    const rows = (entries: readonly DependencyEntry[]) => (
      <ul className="flex flex-col divide-y">
        {entries.map((entry) => (
          <DependencyRow
            disabled={commands.pending || readOnly}
            entry={entry}
            key={entry.id}
            onOpen={onOpenItem}
            onRemove={(removed) => void remove(removed)}
            statuses={statuses}
          />
        ))}
      </ul>
    );
    body = (
      <div className="flex flex-col gap-2">
        <Group entries={dependsOn} side="depends_on">
          {rows(dependsOn)}
        </Group>
        <Group entries={blocks} side="blocks">
          {rows(blocks)}
        </Group>
      </div>
    );
  }

  return (
    <div data-slot="item-dependencies" ref={root}>
      <PanelSection
        action={
          <PanelSectionAdd
            aria-expanded={adding}
            disabled={readOnly || !list.isSuccess}
            label="Add dependency"
            onClick={() => setAdding((now) => !now)}
          />
        }
        title="Dependencies"
      >
        {adding && !readOnly ? (
          <DependencyPicker
            item={node}
            onChoose={(side, other) => void choose(side, other)}
            onClose={() => {
              setAdding(false);
              addAction()?.focus();
            }}
            project={project}
          />
        ) : null}
        {body}
      </PanelSection>
    </div>
  );
}

/**
 * The `dependencies` slot of the detail panel: the section for an epic, a task or a subtask, and
 * nothing for a project, which has no dependencies.
 */
export function dependenciesSlot(actions: DependenciesActions) {
  return (detail: ItemDetail_Serialize): ReactNode =>
    detail.node.kind === "project" ? null : <ItemDependencies detail={detail} {...actions} />;
}

