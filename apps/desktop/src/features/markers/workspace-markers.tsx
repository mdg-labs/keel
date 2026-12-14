import { useMemo } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { Marker } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

/**
 * The markers of the whole workspace: one request, cached under the query's key, which
 * `core-changed` refreshes (`lib/core-events.ts`). The answer holds every kind of marker; the
 * readers below pick the kind they show.
 */
export function useWorkspaceMarkers() {
  return useCoreQuery({ type: "markers", nodes: null }, "markers");
}

/** The entities that carry a duplicate marker, by ID, and whether the markers could be read. */
export type DuplicateMarkers = {
  /** The projects whose key prefix an earlier live project has. */
  prefixes: ReadonlySet<string>;
  /** The statuses whose name an earlier live status of their workflow has. */
  statuses: ReadonlySet<string>;
  /** The fields whose name an earlier live field has. */
  fields: ReadonlySet<string>;
  /** Why the markers could not be read; the sets are empty then, which does not mean "none". */
  error: CoreError | null;
  retry: () => void;
};

const NONE: ReadonlySet<string> = new Set();

/** The IDs of the entities that carry a duplicate marker in `markers`. */
export function duplicatesIn(markers: readonly Marker[]) {
  const prefixes = new Set<string>();
  const statuses = new Set<string>();
  const fields = new Set<string>();
  for (const marker of markers) {
    if (marker.type === "duplicate_prefix") prefixes.add(marker.project);
    if (marker.type !== "duplicate_name") continue;
    if (marker.entity.type === "status") statuses.add(marker.entity.status);
    else fields.add(marker.entity.field);
  }
  return { prefixes, statuses, fields };
}

/**
 * The duplicate prefixes and names of the workspace. While the markers load, and when they could
 * not be read, nothing is marked; a failed read has `error`, so that the page can say so.
 */
export function useDuplicateMarkers(): DuplicateMarkers {
  const query = useWorkspaceMarkers();
  const markers = query.isSuccess ? query.data : undefined;
  const found = useMemo(() => (markers ? duplicatesIn(markers) : null), [markers]);
  return {
    prefixes: found?.prefixes ?? NONE,
    statuses: found?.statuses ?? NONE,
    fields: found?.fields ?? NONE,
    error: query.isError ? query.error : null,
    retry: () => void query.refetch(),
  };
}

/** The badge on a project whose key prefix is taken by an earlier project, or on a status or field whose name is. */
export function DuplicateBadge({ kind }: { kind: "prefix" | "name" }) {
  return (
    <Badge size="sm" variant="warning">
      {kind === "prefix" ? "Duplicate prefix" : "Duplicate name"}
    </Badge>
  );
}

/** The hint where the markers would show, when they could not be read: small, with a retry. */
export function MarkersError({ error, onRetry }: { error: CoreError; onRetry: () => void }) {
  return (
    <p
      className="flex flex-wrap items-center gap-2 text-muted-foreground text-xs"
      role="status"
      title={error.message}
    >
      Duplicates could not be checked.
      <Button onClick={onRetry} size="xs" variant="ghost">
        Try again
      </Button>
    </p>
  );
}
