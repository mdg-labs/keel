import { Undo2Icon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { ItemRow, SkeletonRow, ZONE } from "@/components/item-row/item-row";
import { SectionHeader } from "@/components/item-row/section-header";
import { ItemKey, KindIcon } from "@/components/marks";
import { Skeleton } from "@/components/ui/skeleton";
import { formatRelative, formatTimestamp } from "@/features/history/format-time";
import { NAME_PLACEHOLDER } from "@/features/history/use-history-names";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { ItemRow_Serialize, NodeId } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";
import { TRASH_PAGE_SIZE, useDeletedPages } from "./use-deleted-pages";

const rowId = (id: NodeId) => `deleted-item-${id}`;

/** The zones of a deleted item: key, kind, title (the rest), project, who and when, and the action. */
const TEMPLATE = "grid-cols-[80px_14px_minmax(0,1fr)_minmax(0,8rem)_minmax(0,15rem)_5.5rem]";

/** A name from a list of entities that is read for the page: a placeholder while it loads. */
type Names = (id: string) => string;

function useNames<T extends { id: string }>(
  query: { data?: readonly T[]; isPending: boolean },
  nameOf: (entity: T) => string,
  unknown: string,
): Names {
  const byId = new Map((query.data ?? []).map((entity) => [entity.id, nameOf(entity)]));
  return (id) => (query.isPending ? NAME_PLACEHOLDER : (byId.get(id) ?? unknown));
}

/** The item whose deletion hid this one, as a link that shows its row in the list. */
function Ancestor({ id, onReveal }: { id: NodeId; onReveal: (id: NodeId) => void }) {
  const ancestor = useCoreQuery({ type: "get_item", id, include_deleted: true }, "item");
  const node = ancestor.data?.node;
  return (
    <Button
      className="h-auto p-0 align-baseline"
      onClick={() => onReveal(id)}
      size="xs"
      variant="link"
    >
      {node ? `${node.key} ${node.title}` : "the item above it"}
    </Button>
  );
}

function DeletedItem({
  row,
  project,
  person,
  restoring,
  onRestore,
  onReveal,
}: {
  row: ItemRow_Serialize;
  project: string;
  person: string;
  restoring: boolean;
  onRestore: () => void;
  onReveal: (id: NodeId) => void;
}) {
  const { node } = row;
  const tombstone = node.tombstone;
  const hiddenBy = tombstone?.cascaded_from;
  const readOnly = useReadOnly();
  return (
    <ItemRow
      className={hiddenBy ? "h-auto min-h-8 py-1" : undefined}
      id={rowId(node.id)}
      tabIndex={-1}
      template={TEMPLATE}
    >
      <div className={ZONE} role="cell">
        <ItemKey>{node.key}</ItemKey>
      </div>
      <div className={ZONE} role="cell">
        {node.kind === "project" ? null : <KindIcon kind={node.kind} />}
      </div>
      <div className={ZONE} role="cell">
        <span className="truncate font-medium text-ui">{node.title}</span>
      </div>
      <div className={ZONE} role="cell">
        <span className="truncate text-muted-foreground text-xs">{project}</span>
      </div>
      <div className={ZONE} role="cell">
        {tombstone ? (
          <span
            className="truncate text-muted-foreground text-xs"
            title={formatTimestamp(tombstone.deleted_at)}
          >
            Deleted by {person}, {formatRelative(tombstone.deleted_at)}
          </span>
        ) : null}
      </div>
      <div className={`${ZONE} justify-end`} role="cell">
        {hiddenBy ? null : (
          <Button
            aria-label={`Restore ${node.title}`}
            className="text-ui sm:text-ui"
            disabled={restoring || readOnly}
            onClick={onRestore}
            size="sm"
            variant="ghost"
          >
            <Undo2Icon />
            Restore
          </Button>
        )}
      </div>
      {hiddenBy ? (
        <p className="col-[3/-1] whitespace-normal text-muted-foreground text-xs">
          Deleted with <Ancestor id={hiddenBy} onReveal={onReveal} />. Restore that item to
          restore this one.
        </p>
      ) : null}
    </ItemRow>
  );
}

function LoadingItems() {
  return (
    <Delayed>
      <div aria-label="Loading deleted items" role="status">
        {[0, 1, 2].map((row) => (
          <SkeletonRow key={row} template={TEMPLATE}>
            <Skeleton className="h-3 w-14" />
            <Skeleton className="size-3.5" />
            <Skeleton className="h-3.5 w-3/5" />
            <Skeleton className="h-3 w-16" />
            <Skeleton className="h-3 w-32" />
            <span />
          </SkeletonRow>
        ))}
      </div>
    </Delayed>
  );
}

/**
 * The deleted items of the workspace, newest first and a page at a time, each with who deleted it
 * and when. An item that was deleted on its own has a restore action; one that is hidden only
 * because an item above it was deleted is restored by restoring that item, and its row says so and
 * links to it. In a read-only workspace the restore actions are disabled and the list is still shown. A restored item leaves the list once the core reports the change; a refused
 * restore is shown under the list. The section tells `onEmpty` whether it has nothing to show
 * (`null` while that is not known, and when its read failed, also a refresh of a list that was empty), and draws nothing while `hidden`
 * (the trash page says so when it shows its own empty state), without ending its queries.
 */
export function DeletedItems({
  pageSize = TRASH_PAGE_SIZE,
  onEmpty,
  hidden = false,
}: {
  pageSize?: number;
  onEmpty?: (empty: boolean | null) => void;
  hidden?: boolean;
}) {
  const items = useDeletedPages(pageSize);
  const people = useNames(
    useCoreQuery({ type: "list_people", include_deleted: true }, "people"),
    (person: { id: string; display_name: string }) => person.display_name,
    "an unknown person",
  );
  const projects = useNames(
    useCoreQuery({ type: "list_projects", include_deleted: true }, "projects"),
    (project: { id: string; title: string }) => project.title,
    "an unknown project",
  );
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [failure, setFailure] = useState<string | null>(null);
  // The item the list is being scrolled to, until its row is shown: its page is loaded first when
  // it is not yet. A request is counted so that asking for the same item again runs the effect.
  const revealing = useRef<NodeId | null>(null);
  const [requests, setRequests] = useState(0);
  const { rows, total, hasNextPage, isFetching, isFetchNextPageError, fetchNextPage } = items;
  const known = !items.isPending && items.data !== undefined;
  const cachedEmpty = known && total === 0 && rows.length === 0;
  const empty = known && !items.isError ? cachedEmpty : null;
  useEffect(() => {
    onEmpty?.(empty);
  }, [onEmpty, empty]);

  useEffect(() => {
    const id = revealing.current;
    if (id === null || isFetching) return;
    const target = document.getElementById(rowId(id));
    if (target) {
      target.scrollIntoView({ block: "center" });
      target.focus();
      revealing.current = null;
    } else if (hasNextPage && !isFetchNextPageError) {
      void fetchNextPage({ cancelRefetch: false });
    } else {
      revealing.current = null;
    }
  }, [requests, isFetching, hasNextPage, isFetchNextPageError, fetchNextPage, rows.length]);

  async function restore(row: ItemRow_Serialize) {
    if (readOnly) return;
    setFailure(null);
    try {
      await command.mutateAsync({ type: "restore_item", id: row.node.id });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setFailure(
        isOutcomeUnknown(error)
          ? `It is not known whether ${row.node.key} was restored: ${message}`
          : `${row.node.key} was not restored: ${message}`,
      );
    }
  }

  let body;
  if (items.isPending) {
    body = <LoadingItems />;
  } else if (items.isError && (items.data === undefined || cachedEmpty)) {
    body = (
      <ErrorState
        error={items.error}
        onRetry={() => void items.refetch()}
        title={
          items.data === undefined
            ? "The deleted items could not be loaded"
            : "The deleted items could not be refreshed"
        }
      />
    );
  } else if (empty) {
    body = <p className="px-3 py-2 text-muted-foreground text-xs">No deleted items</p>;
  } else {
    body = (
      <>
        <div aria-label="Deleted items" role="table">
          {rows.map((row) => (
            <DeletedItem
              key={row.node.id}
              onRestore={() => void restore(row)}
              onReveal={(id) => {
                revealing.current = id;
                setRequests((count) => count + 1);
              }}
              person={people(row.node.tombstone?.deleted_by ?? "")}
              project={projects(row.project)}
              restoring={command.isPending}
              row={row}
            />
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-3 px-3 py-1.5 text-muted-foreground text-xs">
          <p aria-live="polite">
            {rows.length.toLocaleString()} of {total.toLocaleString()}
          </p>
          {items.isFetchingNextPage ? <span>Loading more&hellip;</span> : null}
          {hasNextPage && !isFetching && !isFetchNextPageError ? (
            <Button
              onClick={() => void fetchNextPage({ cancelRefetch: false })}
              size="sm"
              variant="outline"
            >
              Load more
            </Button>
          ) : null}
        </div>
        {items.isError ? (
          <ErrorState
            error={items.error}
            onRetry={() =>
              void (isFetchNextPageError ? fetchNextPage({ cancelRefetch: false }) : items.refetch())
            }
            title={
              isFetchNextPageError
                ? "The next deleted items could not be loaded"
                : "The deleted items could not be refreshed"
            }
          />
        ) : null}
      </>
    );
  }

  if (hidden) return null;
  return (
    <section aria-labelledby="deleted-items-heading" className="flex flex-col">
      <SectionHeader count={known ? total : undefined} id="deleted-items-heading" title="Items" />
      {body}
      {failure ? (
        <p className="px-3 py-1.5 text-destructive-foreground text-ui" role="alert">
          {failure}
        </p>
      ) : null}
    </section>
  );
}
