import { createRoute, redirect } from "@tanstack/react-router";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { readLastOpen } from "@/features/shell/device-state";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { useCoreQuery } from "@/lib/use-core";
import { rootRoute } from "./root";

function HomeContent() {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  if (projects.isPending) {
    return <Skeleton aria-label="Loading projects" className="h-4 w-48" role="status" />;
  }
  // The sidebar reports the failed read and offers the retry; this page says nothing of an
  // empty workspace it does not know to be empty.
  if (projects.isError) return null;
  const empty = projects.data.length === 0;
  return (
    <Empty>
      <EmptyHeader>
        <EmptyTitle>{empty ? "This workspace is empty" : "No project open"}</EmptyTitle>
        <EmptyDescription>
          {empty ? "It has no projects yet." : "Choose a project in the sidebar."}
        </EmptyDescription>
      </EmptyHeader>
    </Empty>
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

/** `/` goes to the project and view that were open last; without one it shows the empty state. */
export const homeRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  beforeLoad: () => {
    const last = readLastOpen();
    if (last?.view === "board") {
      throw redirect({
        to: "/projects/$projectId/board",
        params: { projectId: last.projectId },
        replace: true,
      });
    }
    if (last) {
      throw redirect({
        to: "/projects/$projectId/list",
        params: { projectId: last.projectId },
        replace: true,
      });
    }
  },
  component: HomePage,
});
