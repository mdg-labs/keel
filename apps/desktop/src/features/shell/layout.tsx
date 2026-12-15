import { Outlet } from "@tanstack/react-router";
import { useState } from "react";
import { KeelMark } from "@/components/keel-mark";
import { CommandPalette } from "@/features/commands/palette";
import { createRegistry } from "@/features/commands/registry";
import { ActionRegistryProvider } from "@/features/commands/registry-context";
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
  const [registry] = useState(createRegistry);
  const [paletteOpen, setPaletteOpen] = useState(false);
  useUndo();

  // The window is the one bounded height: a view below fills the pane and scrolls inside it, and a
  // reading page that is taller than the pane scrolls the pane.
  return (
    <ActionRegistryProvider registry={registry}>
      <SidebarProvider
        className="h-svh min-h-0"
        onOpenChange={(next) => {
          setOpen(next);
          storeSidebarOpen(next);
        }}
        open={open}
      >
        <AppSidebar onOpenPalette={() => setPaletteOpen(true)} workspaceName={info.workspace.name} />
        <SidebarInset className="min-h-0 overflow-y-auto">
          <HeaderBarFrame workspaceName={info.workspace.name}>
            <SyncedFolderBanner />
            <ReadOnlyBanner />
            <Outlet />
          </HeaderBarFrame>
        </SidebarInset>
      </SidebarProvider>
      <CommandPalette
        onOpenChange={setPaletteOpen}
        open={paletteOpen}
        workspaceId={info.workspace.id}
      />
    </ActionRegistryProvider>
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
    // The mark hangs above the line without moving it: the line stays centred in the window.
    return (
      <main className="flex min-h-svh items-center justify-center p-8">
        <div className="relative">
          <div className="absolute bottom-full left-1/2 mb-4 -translate-x-1/2">
            <KeelMark decorative size={40} />
          </div>
          <Loading label="Opening your workspace" />
        </div>
      </main>
    );
  }
  if (workspace.isError) {
    return (
      <main className="flex min-h-svh flex-col p-8">
        <ErrorState
          error={workspace.error}
          mark={<KeelMark decorative size={40} />}
          onRetry={() => void workspace.refetch()}
          size="view"
          title="The workspace could not be opened"
        />
      </main>
    );
  }
  return <OpenShell info={workspace.data} />;
}
