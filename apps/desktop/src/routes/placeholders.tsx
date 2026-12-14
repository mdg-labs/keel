import { createRoute } from "@tanstack/react-router";
import { ConstructionIcon } from "lucide-react";
import { SettingsLayout } from "@/features/settings/layout/settings-layout";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { EmptyState } from "@/features/shell/states";
import { rootRoute } from "./root";

function Placeholder({ title }: { title: string }) {
  return (
    <>
      <PageHeader name={title} />
      <EmptyState
        description="It will show up here once it is built."
        icon={ConstructionIcon}
        title="This page is not available yet"
      />
    </>
  );
}

export const activityRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/activity",
  component: () => (
    <ReadingPage>
      <Placeholder title="Activity" />
    </ReadingPage>
  ),
});

export const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
  component: SettingsLayout,
});

export const settingsPageRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "$",
  component: () => <Placeholder title="Settings" />,
});
