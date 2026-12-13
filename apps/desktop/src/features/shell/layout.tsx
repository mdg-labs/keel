import { Outlet } from "@tanstack/react-router";
import { useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { SidebarInset, SidebarProvider, SidebarTrigger } from "@/components/ui/sidebar";
import type { WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { useUndo } from "@/features/undo/use-undo";
import { useWorkspaceInfo } from "@/lib/use-core";
import { readSidebarOpen, storeSidebarOpen } from "./device-state";
import { AppSidebar } from "./sidebar";
import { ErrorState, Loading } from "./states";
import { SyncedFolderBanner } from "./synced-folder-banner";

function OpenShell({ info }: { info: WorkspaceInfo_Serialize }) {
  const [open, setOpen] = useState(readSidebarOpen);
  useUndo();

  return (
    <SidebarProvider
      onOpenChange={(next) => {
        setOpen(next);
        storeSidebarOpen(next);
      }}
      open={open}
    >
      <AppSidebar workspaceName={info.workspace.name} />
      <SidebarInset>
        <header className="flex h-12 shrink-0 items-center gap-2 border-b px-3">
          <SidebarTrigger />
        </header>
        <div className="flex flex-1 flex-col gap-4 p-6">
          <SyncedFolderBanner />
          {info.read_only ? (
            <Alert variant="warning">
              <AlertTitle>This workspace is read-only</AlertTitle>
              <AlertDescription>
                It was written by a newer version of Keel. You can read it here; changes are
                refused.
              </AlertDescription>
            </Alert>
          ) : null}
          <Outlet />
        </div>
      </SidebarInset>
    </SidebarProvider>
  );
}

/**
 * The frame of every route: the sidebar around the page. Nothing renders until the workspace is
 * open, and a workspace that cannot be opened is the whole window's error.
 */
export function Shell() {
  const workspace = useWorkspaceInfo();

  // A workspace that failed after it had opened keeps its last answer while a retry runs, and
  // still shows the loading state until the retry ends.
  if (workspace.isPending || (workspace.isError && workspace.isFetching)) {
    return (
      <main className="p-6">
        <Loading label="Opening your workspace" />
      </main>
    );
  }
  if (workspace.isError) {
    return (
      <main className="p-6">
        <ErrorState
          error={workspace.error}
          onRetry={() => void workspace.refetch()}
          title="The workspace could not be opened"
        />
      </main>
    );
  }
  return <OpenShell info={workspace.data} />;
}
