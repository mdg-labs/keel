import { createRoute, redirect, useNavigate } from "@tanstack/react-router";
import { FolderOpenIcon, FolderPlusIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { CreateProjectDialog } from "@/features/projects/create-project-dialog";
import { readLastOpen, readLastView } from "@/features/shell/device-state";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { Delayed, EmptyState } from "@/features/shell/states";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

function EmptyWorkspace() {
  const [creating, setCreating] = useState(false);
  const navigate = useNavigate();
  const readOnly = useReadOnly();
  return (
    <>
      <EmptyState
        action={
          <Button disabled={readOnly} onClick={() => setCreating(true)}>
            <PlusIcon />
            New project
          </Button>
        }
        description="Create a project to start planning."
        icon={FolderPlusIcon}
        title="This workspace is empty"
      />
      <CreateProjectDialog
        onCreated={(projectId) => {
          if (projectId === null) return;
          void navigate({ to: "/projects/$projectId/list", params: { projectId } });
        }}
        onOpenChange={setCreating}
        open={creating}
      />
    </>
  );
}

function HomeContent() {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  if (projects.isPending) {
    return (
      <Delayed>
        <Skeleton aria-label="Loading projects" className="h-4 w-48" role="status" />
      </Delayed>
    );
  }
  // The sidebar reports the failed read and offers the retry; this page says nothing of an
  // empty workspace it does not know to be empty.
  if (projects.isError) return null;
  if (projects.data.length === 0) return <EmptyWorkspace />;
  return (
    <EmptyState
      description="Choose a project in the sidebar."
      icon={FolderOpenIcon}
      title="No project open"
    />
  );
}

function HomePage() {
  return (
    <ReadingPage>
      <PageHeader name="Home" />
      <HomeContent />
    </ReadingPage>
  );
}

/**
 * `/` goes to the project and view that were open last, and to the saved view that was open in
 * that project, if one was; without a project it shows the empty state.
 */
export const homeRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  beforeLoad: () => {
    const last = readLastOpen();
    if (!last) return;
    const view = readLastView(last.projectId) ?? undefined;
    if (last.view === "board") {
      throw redirect({
        to: "/projects/$projectId/board",
        params: { projectId: last.projectId },
        search: { view },
        replace: true,
      });
    }
    if (last.view === "calendar") {
      throw redirect({
        to: "/projects/$projectId/calendar",
        params: { projectId: last.projectId },
        search: { view },
        replace: true,
      });
    }
    if (last.view === "gantt") {
      throw redirect({
        to: "/projects/$projectId/gantt",
        params: { projectId: last.projectId },
        search: { view },
        replace: true,
      });
    }
    throw redirect({
      to: "/projects/$projectId/list",
      params: { projectId: last.projectId },
      search: { view },
      replace: true,
    });
  },
  component: HomePage,
});
