import { useMemo, useState } from "react";
import { ItemKey } from "@/components/marks";
import {
  Combobox,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
} from "@/components/ui/combobox";
import { RadioGroupPrimitive, RadioPrimitive } from "@/components/ui/radio-group";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { ItemRow_Serialize, NodeId, Node_Serialize, Query_Deserialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import type { Side } from "./use-dependencies";

/** The most items the picker lists; the core's largest page. */
const CANDIDATE_LIMIT = 1000;

const SIDES: readonly { side: Side; name: string }[] = [
  { side: "depends_on", name: "Depends on" },
  { side: "blocks", name: "Blocks" },
];

/** The type of a control of the row: UI size, and the 24 px items a 28 px segmented control is made of. */
const SWITCH_ITEM = "h-6 text-ui sm:h-6 sm:text-ui";

/** The epics, tasks and subtasks of a project: the items a dependency can join (never the project). */
function candidateQuestion(project: NodeId): Query_Deserialize {
  return {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [project] } },
        { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
      ],
    },
    page: { limit: CANDIDATE_LIMIT, offset: 0 },
  };
}

const labelOf = (node: Node_Serialize) => `${node.key} ${node.title}`;

/**
 * Chooses the item on the other end of a new dependency of `item`: a direction ("Depends on" or
 * "Blocks") and a searchable list of the live items of the project, without the item itself,
 * found by key and title. Choosing one calls `onChoose`; the core still decides whether the pair
 * is valid. The list opens on typing, on the arrow keys and on a click in the input, so the
 * direction stays within reach. Escape closes the picker (`onClose`). It shows its own loading and
 * error states.
 */
export function DependencyPicker({
  item,
  project,
  onChoose,
  onClose,
}: {
  item: Node_Serialize;
  project: NodeId;
  onChoose: (side: Side, other: NodeId) => void;
  onClose: () => void;
}) {
  const [side, setSide] = useState<Side>("depends_on");
  const [open, setOpen] = useState(false);
  const candidates = useCoreQuery(candidateQuestion(project), "items");

  const nodes = useMemo(
    () =>
      ((candidates.data?.rows ?? []) as ItemRow_Serialize[])
        .map((row) => row.node)
        .filter((node) => node.id !== item.id && node.kind !== "project"),
    [candidates.data, item.id],
  );
  const labels = useMemo(() => new Map(nodes.map((node) => [node.id, node])), [nodes]);

  if (candidates.isError) {
    return (
      <ErrorState
        error={candidates.error}
        onRetry={() => void candidates.refetch()}
        title="The items could not be loaded"
      />
    );
  }
  if (candidates.isPending) {
    return <Skeleton aria-label="Loading items" className="h-7 w-full" role="status" />;
  }

  const truncated = (candidates.data?.total ?? 0) > (candidates.data?.rows.length ?? 0);
  return (
    <div
      className="flex flex-col gap-1"
      data-slot="dependency-picker"
      onKeyDown={(event) => {
        // With the popup closed, Escape cancels the picker instead of closing the panel, whether the
        // focus is on a direction or in the input. An open popup closes first (`onOpenChange`).
        if (event.key === "Escape" && !open) {
          event.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <SegmentedControl
          aria-label="Direction"
          className="shrink-0 rounded-md"
          render={
            <RadioGroupPrimitive
              onValueChange={(value) => {
                const next = SIDES.find((entry) => entry.side === value);
                if (next) setSide(next.side);
              }}
              value={side}
            />
          }
          size="sm"
        >
          {SIDES.map((entry) => (
            <SegmentedControlItem
              className={SWITCH_ITEM}
              key={entry.side}
              render={<RadioPrimitive.Root value={entry.side} />}
            >
              {entry.name}
            </SegmentedControlItem>
          ))}
        </SegmentedControl>
        <div className="min-w-40 flex-1">
          <Combobox
            items={nodes.map((node) => node.id)}
            itemToStringLabel={(id: NodeId) => {
              const node = labels.get(id);
              return node ? labelOf(node) : "";
            }}
            onOpenChange={(next, details) => {
              setOpen(next);
              if (!next && details.reason === "escape-key") onClose();
            }}
            onValueChange={(id: NodeId | null) => {
              if (id !== null) onChoose(side, id);
            }}
            open={open}
            value={null}
          >
            <ComboboxInput
              aria-label={side === "depends_on" ? "Item this one depends on" : "Item this one blocks"}
              autoFocus
              placeholder="Find an item by key or title"
              showTrigger={false}
              size="sm"
            />
            <ComboboxPopup>
              <ComboboxEmpty>No items found.</ComboboxEmpty>
              <ComboboxList>
                {(id: NodeId) => {
                  const node = labels.get(id);
                  return (
                    <ComboboxItem key={id} value={id}>
                      <span className="flex min-w-0 items-baseline gap-2">
                        <ItemKey>{node?.key ?? id}</ItemKey>
                        <span className="truncate">{node?.title}</span>
                      </span>
                    </ComboboxItem>
                  );
                }}
              </ComboboxList>
            </ComboboxPopup>
          </Combobox>
        </div>
      </div>
      {truncated ? (
        <p className="text-muted-foreground text-xs">
          Only the first {CANDIDATE_LIMIT.toLocaleString()} are listed.
        </p>
      ) : null}
    </div>
  );
}
