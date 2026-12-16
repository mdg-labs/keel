import { Undo2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { ItemRow, SkeletonRow, ZONE } from "@/components/item-row/item-row";
import { SectionHeader } from "@/components/item-row/section-header";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { Node_Serialize, SavedView_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { useScopedViews, useViewCommand } from "./use-views";

/** The zones of a deleted view: name (the rest), where it was available, and the action. */
const TEMPLATE = "grid-cols-[minmax(0,1fr)_minmax(0,12rem)_5.5rem]";

function DeletedView({
  view,
  scopeName,
  onFailed,
}: {
  view: SavedView_Serialize;
  scopeName: string;
  onFailed: (message: string | null) => void;
}) {
  const command = useViewCommand();
  const [restoring, setRestoring] = useState(false);
  const readOnly = useReadOnly();

  async function restore() {
    onFailed(null);
    setRestoring(true);
    try {
      await command.run({ type: "restore_view", id: view.id });
    } catch (failure) {
      onFailed(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setRestoring(false);
    }
  }

  return (
    <ItemRow template={TEMPLATE}>
      <div className={ZONE} role="cell">
        <span className="truncate font-medium text-ui">{view.name}</span>
      </div>
      <div className={ZONE} role="cell">
        <span className="truncate text-muted-foreground text-xs">{scopeName}</span>
      </div>
      <div className={`${ZONE} justify-end`} role="cell">
        <Button
          aria-label={`Restore ${view.name}`}
          className="text-ui sm:text-ui"
          disabled={restoring || readOnly}
          onClick={() => void restore()}
          size="sm"
          variant="ghost"
        >
          <Undo2Icon />
          Restore
        </Button>
      </div>
    </ItemRow>
  );
}

/**
 * The deleted saved views of the workspace and of its projects, each with a restore action (off in
 * a read-only workspace). A
 * restored view leaves the list once the core reports the change; a refused restore is shown under
 * the list. The section tells `onEmpty` whether it has nothing to show (`null` while that is not
 * known, and when a read failed), and draws nothing while `hidden`, without ending its queries.
 */
export function DeletedViews({
  onEmpty,
  hidden = false,
}: {
  onEmpty?: (empty: boolean | null) => void;
  hidden?: boolean;
}) {
  const projects = useCoreQuery({ type: "list_projects", include_deleted: true }, "projects");
  const views = useScopedViews(projects.data, true);
  const [failure, setFailure] = useState<string | null>(null);

  const deleted =
    views.status === "success"
      ? views.scopes.flatMap((scope) =>
          scope.views
            .filter((view) => view.tombstone !== null)
            .map((view) => ({
              view,
              scopeName:
                scope.scope.type === "workspace"
                  ? "Workspace"
                  : nameOf(projects.data, scope.scope.project),
            })),
        )
      : undefined;
  const empty = projects.isError || deleted === undefined ? null : deleted.length === 0;
  useEffect(() => {
    onEmpty?.(empty);
  }, [onEmpty, empty]);

  let body;
  if (projects.data === undefined && projects.isError) {
    body = (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The deleted views could not be loaded"
      />
    );
  } else if (projects.isPending || views.status === "pending") {
    body = (
      <Delayed>
        <div aria-label="Loading deleted views" role="status">
          {[0, 1].map((row) => (
            <SkeletonRow key={row} template={TEMPLATE}>
              <Skeleton className="h-3.5 w-2/5" />
              <Skeleton className="h-3 w-16" />
              <span />
            </SkeletonRow>
          ))}
        </div>
      </Delayed>
    );
  } else if (views.status === "error") {
    body = (
      <ErrorState
        error={views.error}
        onRetry={views.retry}
        title="The deleted views could not be loaded"
      />
    );
  } else if (deleted === undefined || deleted.length === 0) {
    body = <p className="px-3 py-2 text-muted-foreground text-xs">No deleted views</p>;
  } else {
    body = (
      <div aria-label="Deleted views" role="table">
        {deleted.map(({ view, scopeName }) => (
          <DeletedView key={view.id} onFailed={setFailure} scopeName={scopeName} view={view} />
        ))}
      </div>
    );
  }

  if (hidden) return null;
  return (
    <section aria-labelledby="deleted-views-heading" className="flex flex-col">
      <SectionHeader count={deleted?.length} id="deleted-views-heading" title="Views" />
      {body}
      {failure ? (
        <p className="px-3 py-1.5 text-destructive-foreground text-ui" role="alert">
          {failure}
        </p>
      ) : null}
    </section>
  );
}

function nameOf(projects: readonly Node_Serialize[] | undefined, id: string): string {
  return projects?.find((project) => project.id === id)?.title ?? "A project";
}
