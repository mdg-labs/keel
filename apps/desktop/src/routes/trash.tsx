import { createRoute } from "@tanstack/react-router";
import { Trash2Icon } from "lucide-react";
import { useState } from "react";
import { DeletedProjects } from "@/features/projects/deleted-projects";
import { PageHeader } from "@/features/shell/header-bar";
import { EmptyState } from "@/features/shell/states";
import { DeletedItems } from "@/features/trash/deleted-items";
import { DeletedViews } from "@/features/views/trash-views";
import { rootRoute } from "./root";

/**
 * The trash: what was deleted and can be restored, as rows in one section for each kind of thing,
 * edge to edge like the other lists. When no section has anything, the page says so once in
 * place of all; the sections stay mounted, so a deletion made while it shows is picked up.
 */
function TrashPage() {
  const [projectsEmpty, setProjectsEmpty] = useState<boolean | null>(null);
  const [itemsEmpty, setItemsEmpty] = useState<boolean | null>(null);
  const [viewsEmpty, setViewsEmpty] = useState<boolean | null>(null);
  const nothing = projectsEmpty === true && itemsEmpty === true && viewsEmpty === true;
  return (
    <div className="flex flex-1 flex-col gap-4 pb-4">
      <PageHeader name="Trash" />
      {nothing ? (
        <EmptyState
          description="Items, projects and views you delete are listed here until you restore them."
          icon={Trash2Icon}
          title="Nothing deleted"
        />
      ) : null}
      <DeletedProjects hidden={nothing} onEmpty={setProjectsEmpty} />
      <DeletedItems hidden={nothing} onEmpty={setItemsEmpty} />
      <DeletedViews hidden={nothing} onEmpty={setViewsEmpty} />
    </div>
  );
}

export const trashRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/trash",
  component: TrashPage,
});
