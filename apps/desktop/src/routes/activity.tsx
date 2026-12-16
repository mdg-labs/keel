import { createRoute } from "@tanstack/react-router";
import { ActivityPage } from "@/features/activity/activity-page";
import { PageHeader } from "@/features/shell/header-bar";
import { rootRoute } from "./root";

/** The activity page: what changed in the workspace, by day. The open item is in the URL, as on every route. */
function ActivityRoute() {
  return (
    <>
      <PageHeader name="Activity" />
      <ActivityPage />
    </>
  );
}

export const activityRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/activity",
  component: ActivityRoute,
});
