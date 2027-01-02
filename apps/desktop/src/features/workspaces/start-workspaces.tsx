import { ArchiveRestoreIcon, BriefcaseIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { WorkspaceSummary_Serialize } from "@/lib/bindings.gen";
import { NewWorkspaceDialog } from "./new-workspace-dialog";
import { useRestoreBackup } from "./restore";
import { folderName, useOpenWorkspace, useStartWorkspaces } from "./use-workspaces";

/** The shape of the workspace buttons that are coming. */
function LoadingWorkspaces() {
  return (
    <Delayed>
      <div aria-label="Loading workspaces" className="flex w-full flex-col gap-1.5" role="status">
        {[0, 1].map((row) => (
          <Skeleton aria-hidden className="h-9 w-full rounded-control" key={row} />
        ))}
      </div>
    </Delayed>
  );
}

function RestoreButton({ disabled = false }: { disabled?: boolean }) {
  const restoreBackup = useRestoreBackup();
  return (
    <Button
      className="self-start"
      disabled={disabled}
      onClick={restoreBackup}
      size="sm"
      variant="ghost"
    >
      <ArchiveRestoreIcon />
      Restore from a backup…
    </Button>
  );
}

function WorkspaceRow({
  workspace,
  disabled,
  opening,
  onChoose,
}: {
  workspace: WorkspaceSummary_Serialize;
  disabled: boolean;
  /** This is the button that was pressed and its workspace is being opened. */
  opening: boolean;
  onChoose: () => void;
}) {
  const unusable = workspace.id == null || workspace.problem != null;
  // Why it cannot be read, or why it is read from an older snapshot and cannot be written.
  const why = workspace.problem ?? workspace.damaged_snapshot;
  return (
    <li>
      <Button
        className="h-auto w-full justify-start whitespace-normal py-2 text-left sm:h-auto"
        disabled={disabled || unusable}
        loading={opening}
        onClick={onChoose}
        variant="outline"
      >
        <BriefcaseIcon />
        <span className="flex min-w-0 flex-col">
          <span className="flex items-center gap-2">
            <span className="truncate">{workspace.name ?? folderName(workspace.dir)}</span>
            {workspace.read_only ? (
              <Badge size="sm" variant="warning">
                Read-only
              </Badge>
            ) : null}
          </span>
          {why != null ? (
            <span className="font-normal text-muted-foreground text-xs">{why}</span>
          ) : null}
        </span>
      </Button>
    </li>
  );
}

/**
 * What the window offers next to "Try again" when the workspace it tried to open at start could
 * not be opened: the workspaces of the data folder and "New workspace…", so that a damaged
 * workspace does not lock the user out of the others. A workspace that cannot be read is listed
 * and cannot be chosen; one that is read-only is badged, and one that is read from an older
 * snapshot says why. Choosing one opens it and the app shows
 * it; when that fails the list stays with the error. "New workspace…" is offered once the list
 * has loaded, and its workspace is opened as soon as it is created. A failed list is an error with
 * its own retry, never an empty list. "Restore from a backup…" does not wait for the list and is
 * offered with a failed one too.
 */
export function StartWorkspaces() {
  const workspaces = useStartWorkspaces();
  const switching = useOpenWorkspace();
  const [creating, setCreating] = useState(false);

  if (workspaces.isPending) {
    return (
      <div className="flex w-full flex-col gap-2">
        <LoadingWorkspaces />
        <RestoreButton />
      </div>
    );
  }
  if (workspaces.isError) {
    return (
      <div className="flex w-full flex-col gap-2">
        <ErrorState
          error={workspaces.error}
          onRetry={() => void workspaces.refetch()}
          title="The workspaces could not be loaded"
        />
        <RestoreButton />
      </div>
    );
  }
  return (
    <section aria-label="Workspaces" className="flex w-full flex-col gap-2">
      {workspaces.data.length > 0 ? (
        <>
          <p className="font-medium text-muted-foreground text-xs">Open another workspace</p>
          <ul className="flex flex-col gap-1.5">
            {workspaces.data.map((workspace) => (
              <WorkspaceRow
                disabled={switching.isPending}
                key={workspace.dir}
                opening={switching.isPending && switching.variables === workspace.id}
                onChoose={() => {
                  if (workspace.id == null) return;
                  switching.mutate(workspace.id);
                }}
                workspace={workspace}
              />
            ))}
          </ul>
        </>
      ) : null}
      {switching.isError ? (
        <ErrorState error={switching.error} title="That workspace could not be opened" />
      ) : null}
      <Button
        className="self-start"
        disabled={switching.isPending}
        onClick={() => setCreating(true)}
        size="sm"
        variant="ghost"
      >
        <PlusIcon />
        New workspace…
      </Button>
      <RestoreButton disabled={switching.isPending} />
      <NewWorkspaceDialog onOpenChange={setCreating} open={creating} />
    </section>
  );
}
