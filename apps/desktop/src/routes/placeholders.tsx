import { createRoute } from "@tanstack/react-router";
import { rootRoute } from "./root";

function Placeholder({ title }: { title: string }) {
  return (
    <section>
      <h1 className="font-heading font-semibold text-xl">{title}</h1>
      <p className="text-muted-foreground text-sm">This page is not available yet.</p>
    </section>
  );
}

export const searchRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/search",
  component: () => <Placeholder title="Search" />,
});

export const activityRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/activity",
  component: () => <Placeholder title="Activity" />,
});

export const trashRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/trash",
  component: () => <Placeholder title="Trash" />,
});

export const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
});

export const settingsIndexRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "/",
  component: () => <Placeholder title="Settings" />,
});

export const settingsPageRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "$",
  component: () => <Placeholder title="Settings" />,
});
