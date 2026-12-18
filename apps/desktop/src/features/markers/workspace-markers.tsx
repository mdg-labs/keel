import { useMemo } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { Marker, StatusCategory } from "@/lib/bindings.gen";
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
  /**
   * The categories a workflow has no live status of, by workflow ID, `todo` before `done`. A
   * workflow without an entry lacks none.
   */
  missing: ReadonlyMap<string, readonly StatusCategory[]>;
  /** Why the markers could not be read; the sets are empty then, which does not mean "none". */
  error: CoreError | null;
  retry: () => void;
};

const NONE: ReadonlySet<string> = new Set();
const NO_MISSING: ReadonlyMap<string, readonly StatusCategory[]> = new Map();

/** The IDs of the entities that carry a duplicate marker in `markers`, and the categories workflows lack. */
export function duplicatesIn(markers: readonly Marker[]) {
  const prefixes = new Set<string>();
  const statuses = new Set<string>();
  const fields = new Set<string>();
  const missing = new Map<string, StatusCategory[]>();
  for (const marker of markers) {
    if (marker.type === "duplicate_prefix") prefixes.add(marker.project);
    if (marker.type === "missing_category") {
      const categories = missing.get(marker.workflow) ?? [];
      categories.push(marker.category);
      categories.sort((a, b) => Number(a === "done") - Number(b === "done"));
      missing.set(marker.workflow, categories);
    }
    if (marker.type !== "duplicate_name") continue;
    if (marker.entity.type === "status") statuses.add(marker.entity.status);
    else fields.add(marker.entity.field);
  }
  return { prefixes, statuses, fields, missing };
}

/**
 * The duplicate prefixes and names of the workspace, and the categories its workflows lack. While
 * the markers load, and when they could not be read, nothing is marked; a failed read has `error`, so that the page can say so.
 */
export function useDuplicateMarkers(): DuplicateMarkers {
  const query = useWorkspaceMarkers();
  const markers = query.isSuccess ? query.data : undefined;
  const found = useMemo(() => (markers ? duplicatesIn(markers) : null), [markers]);
  return {
    prefixes: found?.prefixes ?? NONE,
    statuses: found?.statuses ?? NONE,
    fields: found?.fields ?? NONE,
    missing: found?.missing ?? NO_MISSING,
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

/**
 * The hint where the markers would show, when they could not be read: small, with a retry.
 * `message` names what could not be checked, as the page does that shows other markers than
 * duplicates.
 */
export function MarkersError({
  error,
  onRetry,
  message = "Duplicates could not be checked.",
}: {
  error: CoreError;
  onRetry: () => void;
  message?: string;
}) {
  return (
    <p
      className="flex flex-wrap items-center gap-2 text-muted-foreground text-xs"
      role="status"
      title={error.message}
    >
      {message}
      <Button onClick={onRetry} size="xs" variant="ghost">
        Try again
      </Button>
    </p>
  );
}
