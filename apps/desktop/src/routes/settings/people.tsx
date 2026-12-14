import { createRoute } from "@tanstack/react-router";
import { PeopleList } from "@/features/settings/people/people-list";
import { PageHeader } from "@/features/shell/header-bar";
import { settingsRoute } from "../placeholders";

export const settingsPeopleRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "people",
  component: () => (
    <>
      <PageHeader heading={false} name="People" parent={{ name: "Settings", to: "/settings" }} />
      <PeopleList />
    </>
  ),
});
