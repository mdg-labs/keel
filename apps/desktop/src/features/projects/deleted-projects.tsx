import { Undo2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { ItemRow, SkeletonRow, ZONE } from "@/components/item-row/item-row";
import { SectionHeader } from "@/components/item-row/section-header";
import { ItemKey } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { useProjectCommand } from "./project-data";

/** The zones of a deleted project: key, name (the rest) and the action. */
const TEMPLATE = "grid-cols-[80px_minmax(0,1fr)_5.5rem]";

function DeletedProject({
  project,
  onFailed,
}: {
  project: Node_Serialize;
  onFailed: (message: string | null) => void;
}) {
  const command = useProjectCommand();
  const readOnly = useReadOnly();
  const [restoring, setRestoring] = useState(false);

  async function restore() {
    onFailed(null);
    setRestoring(true);
    try {
      await command.run({ type: "restore_project", id: project.id });
    } catch (failure) {
      onFailed(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setRestoring(false);
    }
  }

  return (
    <ItemRow template={TEMPLATE}>
      <div className={ZONE} role="cell">
        <ItemKey>{project.key}</ItemKey>
      </div>
      <div className={ZONE} role="cell">
        <span className="truncate font-medium text-ui">{project.title}</span>
      </div>
      <div className={`${ZONE} justify-end`} role="cell">
        <Button
          aria-label={`Restore ${project.title}`}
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
 * The deleted projects of the workspace, each with a restore action. A restored project leaves
 * the list once the core reports the change; a refused restore is shown under the list. The
 * section tells `onEmpty` whether it has nothing to show (`null` while that is not known, and
 * when its read failed), and draws nothing while `hidden` (the trash page says so when it shows
 * its own empty state), without ending its query.
 */
export function DeletedProjects({
  onEmpty,
  hidden = false,
}: {
  onEmpty?: (empty: boolean | null) => void;
  hidden?: boolean;
}) {
  const projects = useCoreQuery({ type: "list_projects", include_deleted: true }, "projects");
  const [failure, setFailure] = useState<string | null>(null);

  const deleted = projects.data?.filter((project) => project.tombstone !== null);
  const empty = projects.isError || deleted === undefined ? null : deleted.length === 0;
  useEffect(() => {
    onEmpty?.(empty);
  }, [onEmpty, empty]);

  let body;
  if (projects.isPending) {
    body = (
      <Delayed>
        <div aria-label="Loading deleted projects" role="status">
          {[0, 1].map((row) => (
            <SkeletonRow key={row} template={TEMPLATE}>
              <Skeleton className="h-3 w-14" />
              <Skeleton className="h-3.5 w-2/5" />
              <span />
            </SkeletonRow>
          ))}
        </div>
      </Delayed>
    );
  } else if (projects.isError) {
    body = (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The deleted projects could not be loaded"
      />
    );
  } else if (deleted === undefined || deleted.length === 0) {
    body = <p className="px-3 py-2 text-muted-foreground text-xs">No deleted projects</p>;
  } else {
    body = (
      <div aria-label="Deleted projects" role="table">
        {deleted.map((project) => (
          <DeletedProject key={project.id} onFailed={setFailure} project={project} />
        ))}
      </div>
    );
  }

  if (hidden) return null;
  return (
    <section aria-labelledby="deleted-projects-heading" className="flex flex-col">
      <SectionHeader count={deleted?.length} id="deleted-projects-heading" title="Projects" />
      {body}
      {failure ? (
        <p className="px-3 py-1.5 text-destructive-foreground text-ui" role="alert">
          {failure}
        </p>
      ) : null}
    </section>
  );
}
