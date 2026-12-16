import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import {
  Combobox,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
} from "@/components/ui/combobox";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type {
  ItemRow_Serialize,
  Node_Serialize,
  NodeId,
  Query_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreQuery } from "@/lib/use-core";
import { movableParents, parentKindsToRead } from "./allowed-parents";

/** The most items the picker reads as possible parents; the core's largest page. */
const PARENT_LIMIT = 1000;

/** The epics and tasks of a project that an item of `item`'s kind can be moved under. */
function useParentRows(projectId: NodeId, item: Node_Serialize) {
  const kinds = item.kind === "project" ? [] : parentKindsToRead(item.kind);
  const question: Query_Deserialize = {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [projectId] } },
        { type: "predicate", value: { type: "kind", kinds } },
      ],
    },
    page: { limit: PARENT_LIMIT, offset: 0 },
  };
  const rows = useQuery({
    queryKey: coreQueryKey(question),
    queryFn: () => ask(question, "items"),
    enabled: kinds.length > 0,
  });
  return {
    isPending: kinds.length > 0 && rows.isPending,
    error: rows.error as CoreError | null,
    refetch: () => void rows.refetch(),
    rows: (rows.data?.rows ?? []) as ItemRow_Serialize[],
    truncated: (rows.data?.total ?? 0) > (rows.data?.rows.length ?? 0),
  };
}

const label = (node: Node_Serialize) => `${node.key} ${node.title}`;

/**
 * Chooses the parent of `item`: the project and the epics or tasks of its project that the
 * hierarchy rule allows for its kind, without the item and its own subtree. `value` is the node it
 * is shown under now, and `onChange` gets the one chosen; the core still decides whether the move
 * is valid. Shows its own loading and error states. The current parent shows its key and title
 * even when it is beyond the listed candidates: it is read on its own then.
 */
export function ParentPicker({
  item,
  projectId,
  value,
  onChange,
  disabled = false,
  invalid = false,
  autoFocus = false,
}: {
  item: Node_Serialize;
  projectId: NodeId;
  value: NodeId;
  onChange: (parent: NodeId) => void;
  disabled?: boolean;
  invalid?: boolean;
  /** Focuses the input once the picker has loaded. */
  autoFocus?: boolean;
}) {
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const candidates = useParentRows(projectId, item);

  const parents = useMemo(
    () => (project.data ? movableParents(item, project.data, candidates.rows) : []),
    [item, project.data, candidates.rows],
  );
  const labels = useMemo(() => new Map(parents.map((parent) => [parent.id, label(parent)])), [parents]);

  // The current parent that the candidates do not list (more than the page holds) is read alone.
  const lookup = !!project.data && !candidates.isPending && !candidates.error && !labels.has(value);
  const currentQuestion: Query_Deserialize = { type: "get_item", id: value };
  const current = useQuery({
    queryKey: coreQueryKey(currentQuestion),
    queryFn: () => ask(currentQuestion, "item"),
    enabled: lookup,
  });
  const currentLabel = current.data ? label(current.data.node) : null;

  const error = project.error ?? candidates.error ?? (lookup ? current.error : null);
  if (error) {
    return (
      <ErrorState
        error={error}
        onRetry={() => {
          if (project.isError) void project.refetch();
          if (candidates.error) candidates.refetch();
          if (lookup && current.isError) void current.refetch();
        }}
        title="The parents could not be loaded"
      />
    );
  }
  if (project.isPending || candidates.isPending || (lookup && current.isPending)) {
    return <Skeleton aria-label="Loading parents" className="h-8 w-full" role="status" />;
  }
  if (!project.data) {
    return (
      <ErrorState error={{ message: "This project no longer exists." }} title="The parents could not be loaded" />
    );
  }

  return (
    <div className="flex flex-col gap-1">
      <Combobox
        disabled={disabled}
        items={parents.map((parent) => parent.id)}
        itemToStringLabel={(id: NodeId) => labels.get(id) ?? (id === value ? currentLabel : null) ?? ""}
        onValueChange={(next: NodeId | null) => {
          if (next !== null && next !== value) onChange(next);
        }}
        value={value}
      >
        <ComboboxInput
          aria-invalid={invalid}
          aria-label="Parent"
          autoFocus={autoFocus}
          placeholder="Choose a parent"
        />
        <ComboboxPopup>
          <ComboboxEmpty>No parents found.</ComboboxEmpty>
          <ComboboxList>
            {(id: NodeId) => (
              <ComboboxItem key={id} value={id}>
                {labels.get(id) ?? id}
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxPopup>
      </Combobox>
      {candidates.truncated ? (
        <p className="text-muted-foreground text-xs">
          Only the first {PARENT_LIMIT.toLocaleString()} are listed.
        </p>
      ) : null}
    </div>
  );
}
