import { createRoute } from "@tanstack/react-router";
import { ConstructionIcon } from "lucide-react";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { EmptyState } from "@/features/shell/states";
import { rootRoute } from "./root";

function Placeholder({ title }: { title: string }) {
  return (
    <ReadingPage>
      <PageHeader name={title} />
      <EmptyState
        description="It will show up here once it is built."
        icon={ConstructionIcon}
        title="This page is not available yet"
      />
    </ReadingPage>
  );
}

export const activityRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/activity",
  component: () => <Placeholder title="Activity" />,
});

export const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
});

export const settingsPageRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "$",
  component: () => <Placeholder title="Settings" />,
});
