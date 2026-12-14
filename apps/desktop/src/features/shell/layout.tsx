import { Outlet } from "@tanstack/react-router";
import { useState } from "react";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import type { WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { useUndo } from "@/features/undo/use-undo";
import { useWorkspaceInfo } from "@/lib/use-core";
import { readSidebarOpen, storeSidebarOpen } from "./device-state";
import { HeaderBarFrame } from "./header-bar";
import { ReadOnlyBanner } from "./read-only-banner";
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
        <HeaderBarFrame workspaceName={info.workspace.name}>
          <SyncedFolderBanner />
          <ReadOnlyBanner />
          <Outlet />
        </HeaderBarFrame>
      </SidebarInset>
    </SidebarProvider>
  );
}

/**
 * The frame of every route: the sidebar, the header bar and the notices around the page. Nothing
 * renders until the workspace is open, and a workspace that cannot be opened is the whole window's
 * error.
 */
export function Shell() {
  const workspace = useWorkspaceInfo();

  // A workspace that failed after it had opened keeps its last answer while a retry runs, and
  // still shows the loading state until the retry ends.
  if (workspace.isPending || (workspace.isError && workspace.isFetching)) {
    return (
      <main className="flex min-h-svh items-center justify-center p-8">
        <Loading label="Opening your workspace" />
      </main>
    );
  }
  if (workspace.isError) {
    return (
      <main className="flex min-h-svh flex-col p-8">
        <ErrorState
          error={workspace.error}
          onRetry={() => void workspace.refetch()}
          size="view"
          title="The workspace could not be opened"
        />
      </main>
    );
  }
  return <OpenShell info={workspace.data} />;
}
