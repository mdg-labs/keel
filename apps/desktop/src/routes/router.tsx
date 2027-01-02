import { createRouter, type RouterHistory } from "@tanstack/react-router";
import { trackHistory } from "@/features/item-detail/open-page";
import { homeRoute } from "./home";
import { itemPageRoute } from "./item-page";
import { activityRoute } from "./activity";
import { settingsPageRoute, settingsRoute } from "./placeholders";
import { settingsIndexRoute } from "./settings";
import { settingsFieldRoute, settingsFieldsRoute } from "./settings/fields";
import { settingsPeopleRoute } from "./settings/people";
import { projectSettingsRoute } from "./settings/project";
import { settingsWorkflowRoute, settingsWorkflowsRoute } from "./settings/workflows";
import {
  projectBoardRoute,
  projectCalendarRoute,
  projectGanttRoute,
  projectListRoute,
} from "./project";
import { RootError, rootRoute } from "./root";
import { searchRoute } from "./search";
import { trashRoute } from "./trash";

export const routeTree = rootRoute.addChildren([
  homeRoute,
  projectListRoute,
  projectBoardRoute,
  projectCalendarRoute,
  projectGanttRoute,
  itemPageRoute,
  projectSettingsRoute,
  searchRoute,
  activityRoute,
  trashRoute,
  settingsRoute.addChildren([
    settingsIndexRoute,
    settingsWorkflowsRoute,
    settingsWorkflowRoute,
    settingsFieldsRoute,
    settingsFieldRoute,
    settingsPeopleRoute,
    settingsPageRoute,
  ]),
]);

/** What every router of the app is built with, whatever its route tree. */
export const routerOptions = {
  defaultErrorComponent: RootError,
};

/** The router of the app: `main.tsx` gives it the history of the window, tests a memory history. */
export function createAppRouter(history: RouterHistory) {
  trackHistory(history);
  return createRouter({ ...routerOptions, routeTree, history });
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof createAppRouter>;
  }
}
