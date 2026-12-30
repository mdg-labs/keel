import {
  ArchiveRestoreIcon,
  BriefcaseIcon,
  ChevronsUpDownIcon,
  PencilIcon,
  PlusIcon,
} from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuPopup,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import { SidebarMenu, SidebarMenuButton, SidebarMenuItem } from "@/components/ui/sidebar";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { WorkspaceSummary_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { NewWorkspaceDialog } from "./new-workspace-dialog";
import { RenameWorkspaceDialog } from "./rename-workspace-dialog";
import { useRestoreBackup } from "./restore";
import { folderName, useOpenWorkspace, useWorkspaces } from "./use-workspaces";

/** The shape of the workspace rows that are coming: the briefcase icon and a name. */
function LoadingWorkspaces() {
  return (
    <Delayed>
      <div aria-label="Loading workspaces" className="flex flex-col" role="status">
        {["w-28", "w-20"].map((name) => (
          <div aria-hidden className="flex h-8 items-center gap-2 px-2" key={name}>
            <Skeleton className="size-4 shrink-0" />
            <Skeleton className={`h-3.5 ${name}`} />
          </div>
        ))}
      </div>
    </Delayed>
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
  /** This is the row that was chosen and its workspace is being opened. */
  opening: boolean;
  onChoose: () => void;
}) {
  const unusable = workspace.id == null || workspace.problem != null;
  // Why it cannot be read, or why it is read from an older snapshot and cannot be written.
  const why = workspace.problem ?? workspace.damaged_snapshot;
  return (
    <MenuItem closeOnClick={false} disabled={disabled || unusable} onClick={onChoose}>
      {opening ? <Spinner aria-label="Opening the workspace" /> : <BriefcaseIcon />}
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
          <span className="whitespace-normal text-muted-foreground text-xs">{why}</span>
        ) : null}
      </span>
    </MenuItem>
  );
}

/**
 * The header of the sidebar: the name of the open workspace, which opens a menu with the other
 * workspaces of the data folder, "New workspace…", "Rename workspace…" and "Restore from a
 * backup…". The list is read when the menu opens. A workspace that cannot be read is listed and
 * cannot be chosen; one that is read-only is badged, and one that is read from an older snapshot
 * says why. Choosing one opens it and shows it from the
 * start page; when that fails the menu stays open with the error, and the workspace that was open
 * is still the one shown.
 */
export function WorkspaceSwitcher({ workspaceName }: { workspaceName: string }) {
  const [open, setOpen] = useState(false);
  const [dialog, setDialog] = useState<"new" | "rename" | null>(null);
  const workspaces = useWorkspaces(open);
  const switching = useOpenWorkspace();
  const restoreBackup = useRestoreBackup();
  const readOnly = useReadOnly();

  function onOpenChange(next: boolean) {
    // The menu stays as it is while a workspace opens.
    if (!next && switching.isPending) return;
    setOpen(next);
    if (!next) switching.reset();
  }

  function pick(dialogToOpen: "new" | "rename") {
    setOpen(false);
    setDialog(dialogToOpen);
  }

  let others;
  if (workspaces.isPending) {
    others = <LoadingWorkspaces />;
  } else if (workspaces.isError) {
    others = (
      <div className="p-1">
        <ErrorState
          error={workspaces.error}
          onRetry={() => void workspaces.refetch()}
          title="The workspaces could not be loaded"
        />
      </div>
    );
  } else if (workspaces.data.others.length === 0) {
    others = <p className="px-2 py-1.5 text-muted-foreground text-ui">No other workspaces</p>;
  } else {
    others = workspaces.data.others.map((workspace) => (
      <WorkspaceRow
        disabled={switching.isPending}
        key={workspace.dir}
        opening={switching.isPending && switching.variables === workspace.id}
        onChoose={() => {
          if (workspace.id == null) return;
          switching.mutate(workspace.id, { onSuccess: () => setOpen(false) });
        }}
        workspace={workspace}
      />
    ));
  }

  return (
    <>
      <SidebarMenu>
        <SidebarMenuItem>
          <Menu onOpenChange={onOpenChange} open={open}>
            <MenuTrigger
              render={<SidebarMenuButton className="font-medium" title={workspaceName} />}
            >
              <span className="truncate">{workspaceName}</span>
              <ChevronsUpDownIcon className="ms-auto" />
            </MenuTrigger>
            <MenuPopup align="start" className="w-64">
              <MenuGroup>
                <MenuGroupLabel>Workspaces</MenuGroupLabel>
                {others}
              </MenuGroup>
              {switching.isError ? (
                <div className="p-1">
                  <ErrorState
                    error={switching.error}
                    title="The workspace could not be opened"
                  />
                </div>
              ) : null}
              <MenuSeparator />
              <MenuItem disabled={switching.isPending} onClick={() => pick("new")}>
                <PlusIcon />
                New workspace…
              </MenuItem>
              <MenuItem disabled={switching.isPending || readOnly} onClick={() => pick("rename")}>
                <PencilIcon />
                Rename workspace…
              </MenuItem>
              <MenuItem
                disabled={switching.isPending}
                onClick={() => {
                  setOpen(false);
                  restoreBackup();
                }}
              >
                <ArchiveRestoreIcon />
                Restore from a backup…
              </MenuItem>
            </MenuPopup>
          </Menu>
        </SidebarMenuItem>
      </SidebarMenu>
      <NewWorkspaceDialog
        onOpenChange={(next) => setDialog(next ? "new" : null)}
        open={dialog === "new"}
      />
      <RenameWorkspaceDialog
        currentName={workspaceName}
        onOpenChange={(next) => setDialog(next ? "rename" : null)}
        open={dialog === "rename"}
      />
    </>
  );
}
