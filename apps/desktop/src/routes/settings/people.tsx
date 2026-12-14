import { createRoute } from "@tanstack/react-router";
import { PeopleList } from "@/features/settings/people/people-list";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { settingsRoute } from "../placeholders";

export const settingsPeopleRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "people",
  component: () => (
    <ReadingPage>
      <PageHeader heading={false} name="Settings" />
      <PeopleList />
    </ReadingPage>
  ),
});
