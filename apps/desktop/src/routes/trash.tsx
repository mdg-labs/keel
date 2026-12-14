import { createRoute } from "@tanstack/react-router";
import { DeletedProjects } from "@/features/projects/deleted-projects";
import { DeletedItems } from "@/features/trash/deleted-items";
import { rootRoute } from "./root";

/** The trash: what was deleted and can be restored, one section for each kind of thing. */
function TrashPage() {
  return (
    <div className="flex flex-col gap-6">
      <h1 className="font-heading font-semibold text-xl">Trash</h1>
      <DeletedProjects />
      <DeletedItems />
    </div>
  );
}

export const trashRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/trash",
  component: TrashPage,
});
