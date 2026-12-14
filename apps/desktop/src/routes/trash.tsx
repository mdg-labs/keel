import { createRoute } from "@tanstack/react-router";
import { DeletedProjects } from "@/features/projects/deleted-projects";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { DeletedItems } from "@/features/trash/deleted-items";
import { rootRoute } from "./root";

/** The trash: what was deleted and can be restored, one section for each kind of thing. */
function TrashPage() {
  return (
    <ReadingPage className="gap-6">
      <PageHeader name="Trash" />
      <DeletedProjects />
      <DeletedItems />
    </ReadingPage>
  );
}

export const trashRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/trash",
  component: TrashPage,
});
