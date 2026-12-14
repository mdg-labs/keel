import { BriefcaseIcon, ChevronsUpDownIcon, PencilIcon, PlusIcon } from "lucide-react";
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
import { ErrorState, Loading } from "@/features/shell/states";
import type { WorkspaceSummary_Serialize } from "@/lib/bindings.gen";
import { NewWorkspaceDialog } from "./new-workspace-dialog";
import { RenameWorkspaceDialog } from "./rename-workspace-dialog";
import { useOpenWorkspace, useWorkspaces } from "./use-workspaces";

/** The last part of a folder path: how a workspace that cannot be read is told apart. */
function folderName(dir: string): string {
  return dir.split(/[\\/]/).filter(Boolean).pop() ?? dir;
}

function WorkspaceRow({
  workspace,
  disabled,
  onChoose,
}: {
  workspace: WorkspaceSummary_Serialize;
  disabled: boolean;
  onChoose: () => void;
}) {
  const unusable = workspace.id == null || workspace.problem != null;
  return (
    <MenuItem closeOnClick={false} disabled={disabled || unusable} onClick={onChoose}>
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
        {workspace.problem != null ? (
          <span className="whitespace-normal text-muted-foreground text-xs">{workspace.problem}</span>
        ) : null}
      </span>
    </MenuItem>
  );
}

/**
 * The header of the sidebar: the name of the open workspace, which opens a menu with the other
 * workspaces of the data folder, "New workspace…" and "Rename workspace…". The list is read when
 * the menu opens. A workspace that cannot be read is listed and cannot be chosen; one that is
 * read-only is badged. Choosing one opens it and shows it from the start page; when that fails
 * the menu stays open with the error, and the workspace that was open is still the one shown.
 */
export function WorkspaceSwitcher({ workspaceName }: { workspaceName: string }) {
  const [open, setOpen] = useState(false);
  const [dialog, setDialog] = useState<"new" | "rename" | null>(null);
  const workspaces = useWorkspaces(open);
  const switching = useOpenWorkspace();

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
    others = (
      <div className="px-2 py-1.5">
        <Loading label="Loading workspaces" />
      </div>
    );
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
              {switching.isPending ? (
                <div className="px-2 py-1.5">
                  <Loading label="Opening the workspace" />
                </div>
              ) : null}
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
              <MenuItem disabled={switching.isPending} onClick={() => pick("rename")}>
                <PencilIcon />
                Rename workspace…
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
