import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { TableBody, TableCell, TableRow } from "@/components/ui/table";
import { ErrorState } from "@/features/shell/states";
import type { Filter_Deserialize, SortSpec_Deserialize } from "@/lib/bindings.gen";
import { type CellContext, COLUMNS } from "./columns";
import { ListRow } from "./list-row";
import { useItemPages } from "./use-item-pages";

/**
 * One group of a grouped list: a header with the group's name and how many items the core says it
 * holds (not how many are loaded), its rows a page at a time with "Load more", and nothing at all
 * while the group is empty. Each group is its own query, so a group's pages never mix with
 * another's.
 */
export function GroupSection({
  label,
  filter,
  sort,
  pageSize,
  context,
  onOpenItem,
}: {
  label: string;
  filter: Filter_Deserialize;
  sort: readonly SortSpec_Deserialize[];
  pageSize: number;
  context: CellContext;
  onOpenItem: (id: string) => void;
}) {
  const items = useItemPages(filter, sort, pageSize);
  const {
    rows,
    total,
    hasNextPage,
    isFetching,
    isFetchingNextPage,
    isFetchNextPageError,
    fetchNextPage,
  } = items;
  const span = COLUMNS.length;

  if (items.isPending) {
    return (
      <TableBody aria-label={`Loading ${label}`} role="status">
        <TableRow>
          <TableCell colSpan={span}>
            <Skeleton className="h-4 w-full min-w-12" />
          </TableCell>
        </TableRow>
      </TableBody>
    );
  }
  if (items.isError && items.data === undefined) {
    return (
      <TableBody>
        <TableRow>
          <TableCell colSpan={span}>
            <ErrorState
              error={items.error}
              onRetry={() => void items.refetch()}
              title={`The items of ${label} could not be loaded`}
            />
          </TableCell>
        </TableRow>
      </TableBody>
    );
  }
  if (total === 0 && rows.length === 0) return null;
  return (
    <TableBody aria-label={label} data-testid="list-group">
      <TableRow className="bg-muted/40">
        <TableCell colSpan={span}>
          <h3 className="inline font-medium text-sm">{label}</h3>{" "}
          <span aria-label={`${total} items`} className="text-muted-foreground text-xs">
            {total.toLocaleString()}
          </span>
        </TableCell>
      </TableRow>
      {rows.map((row) => (
        <ListRow context={context} key={row.node.id} onOpenItem={onOpenItem} row={row} />
      ))}
      {items.isError || hasNextPage ? (
        <TableRow>
          <TableCell colSpan={span}>
            {items.isError ? (
              <ErrorState
                error={items.error}
                onRetry={() => void (isFetchNextPageError ? fetchNextPage() : items.refetch())}
                title={
                  isFetchNextPageError
                    ? "The next items could not be loaded"
                    : "The items could not be refreshed"
                }
              />
            ) : null}
            {hasNextPage && !isFetchNextPageError ? (
              // Not while the loaded pages are being refreshed: the next page would be added to
              // the pages from before the change.
              <Button
                disabled={isFetching}
                onClick={() => void fetchNextPage({ cancelRefetch: false })}
                size="sm"
                variant="outline"
              >
                {isFetchingNextPage
                  ? "Loading more…"
                  : `Load more in ${label} (${rows.length.toLocaleString()} of ${total.toLocaleString()})`}
              </Button>
            ) : null}
          </TableCell>
        </TableRow>
      ) : null}
    </TableBody>
  );
}
