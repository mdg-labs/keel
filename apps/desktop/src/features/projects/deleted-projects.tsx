import { Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { useProjectCommand } from "./project-data";

function DeletedProject({
  project,
  onFailed,
}: {
  project: Node_Serialize;
  onFailed: (message: string | null) => void;
}) {
  const command = useProjectCommand();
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
    <li className="flex items-center justify-between gap-3 py-2">
      <span className="min-w-0 truncate">
        <span className="font-mono text-muted-foreground text-xs">{project.key}</span>{" "}
        {project.title}
      </span>
      <Button
        aria-label={`Restore ${project.title}`}
        disabled={restoring}
        onClick={() => void restore()}
        size="sm"
        variant="outline"
      >
        <Undo2Icon />
        Restore
      </Button>
    </li>
  );
}

/**
 * The deleted projects of the workspace, each with a restore action. A restored project leaves
 * the list once the core reports the change; a refused restore is shown under the list.
 */
export function DeletedProjects() {
  const projects = useCoreQuery({ type: "list_projects", include_deleted: true }, "projects");
  const [failure, setFailure] = useState<string | null>(null);

  let body;
  if (projects.isPending) {
    body = (
      <div aria-label="Loading deleted projects" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-9 w-full" />
        <Skeleton className="h-9 w-full" />
      </div>
    );
  } else if (projects.isError) {
    body = (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The deleted projects could not be loaded"
      />
    );
  } else {
    const deleted = projects.data.filter((project) => project.tombstone !== null);
    body =
      deleted.length === 0 ? (
        <p className="text-muted-foreground text-sm">No deleted projects</p>
      ) : (
        <ul className="divide-y rounded-lg border px-3">
          {deleted.map((project) => (
            <DeletedProject key={project.id} onFailed={setFailure} project={project} />
          ))}
        </ul>
      );
  }

  return (
    <section aria-labelledby="deleted-projects-heading" className="flex flex-col gap-3">
      <h2 className="font-heading font-semibold text-lg" id="deleted-projects-heading">
        Projects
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
