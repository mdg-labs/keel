import { createRoute } from "@tanstack/react-router";
import { PeopleList } from "@/features/settings/people/people-list";
import { settingsRoute } from "../placeholders";

export const settingsPeopleRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "people",
  component: PeopleList,
});
