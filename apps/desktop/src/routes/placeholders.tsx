import { createRoute } from "@tanstack/react-router";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { rootRoute } from "./root";

function Placeholder({ title }: { title: string }) {
  return (
    <ReadingPage>
      <PageHeader name={title} />
      <p className="text-muted-foreground text-sm">This page is not available yet.</p>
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
