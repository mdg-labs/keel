import { Undo2Icon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { formatTimestamp } from "@/features/history/format-time";
import { NAME_PLACEHOLDER } from "@/features/history/use-history-names";
import { ErrorState } from "@/features/shell/states";
import type { ItemRow_Serialize, NodeId } from "@/lib/bindings.gen";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";
import { TRASH_PAGE_SIZE, useDeletedPages } from "./use-deleted-pages";

const rowId = (id: NodeId) => `deleted-item-${id}`;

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
  return (
    <TableRow id={rowId(node.id)} tabIndex={-1}>
      <TableCell className="max-w-72 truncate">
        <span className="font-mono text-muted-foreground text-xs">{node.key}</span> {node.title}
      </TableCell>
      <TableCell>{project}</TableCell>
      <TableCell className="whitespace-normal">
        {tombstone ? (
          <p>
            {person} · {formatTimestamp(tombstone.deleted_at)}
          </p>
        ) : null}
        {hiddenBy ? (
          <p className="text-muted-foreground text-xs">
            Deleted with <Ancestor id={hiddenBy} onReveal={onReveal} />. Restore that item to
            restore this one.
          </p>
        ) : null}
      </TableCell>
      <TableCell className="text-end">
        {hiddenBy ? null : (
          <Button
            aria-label={`Restore ${node.title}`}
            disabled={restoring}
            onClick={onRestore}
            size="sm"
            variant="outline"
          >
            <Undo2Icon />
            Restore
          </Button>
        )}
      </TableCell>
    </TableRow>
  );
}

function LoadingItems() {
  return (
    <div aria-label="Loading deleted items" className="flex flex-col gap-2" role="status">
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
    </div>
  );
}

/**
 * The deleted items of the workspace, newest first and a page at a time, each with who deleted it
 * and when. An item that was deleted on its own has a restore action; one that is hidden only
 * because an item above it was deleted is restored by restoring that item, and its row says so and
 * links to it. A restored item leaves the list once the core reports the change; a refused
 * restore is shown under the list.
 */
export function DeletedItems({ pageSize = TRASH_PAGE_SIZE }: { pageSize?: number }) {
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
  const [failure, setFailure] = useState<string | null>(null);
  // The item the list is being scrolled to, until its row is shown: its page is loaded first when
  // it is not yet. A request is counted so that asking for the same item again runs the effect.
  const revealing = useRef<NodeId | null>(null);
  const [requests, setRequests] = useState(0);
  const { rows, total, hasNextPage, isFetching, isFetchNextPageError, fetchNextPage } = items;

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
    setFailure(null);
    try {
      await command.mutateAsync({ type: "restore_item", id: row.node.id });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setFailure(`${row.node.key} was not restored: ${message}`);
    }
  }

  let body;
  if (items.isPending) {
    body = <LoadingItems />;
  } else if (items.isError && items.data === undefined) {
    body = (
      <ErrorState
        error={items.error}
        onRetry={() => void items.refetch()}
        title="The deleted items could not be loaded"
      />
    );
  } else if (total === 0 && rows.length === 0) {
    body = (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Nothing deleted</EmptyTitle>
          <EmptyDescription>Items you delete are listed here until you restore them.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  } else {
    body = (
      <>
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Item</TableHead>
                <TableHead>Project</TableHead>
                <TableHead>Deleted by</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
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
            </TableBody>
          </Table>
        </div>
        <div className="flex flex-wrap items-center gap-3 text-muted-foreground text-sm">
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

  return (
    <section aria-labelledby="deleted-items-heading" className="flex flex-col gap-3">
      <h2 className="font-heading font-semibold text-lg" id="deleted-items-heading">
        Items
      </h2>
      {body}
      {failure ? (
        <p className="text-destructive-foreground text-sm" role="alert">
          {failure}
        </p>
      ) : null}
    </section>
  );
}
