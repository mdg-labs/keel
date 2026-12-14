import { createRoute } from "@tanstack/react-router";
import { FieldList } from "@/features/settings/fields/field-list";
import { FieldPage } from "@/features/settings/fields/field-page";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { settingsRoute } from "../placeholders";

export const settingsFieldsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields",
  component: () => (
    <ReadingPage>
      <PageHeader heading={false} name="Settings" />
      <FieldList />
    </ReadingPage>
  ),
});

export const settingsFieldRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields/$fieldId",
  component: () => (
    <ReadingPage>
      <PageHeader heading={false} name="Settings" />
      <FieldPage fieldId={settingsFieldRoute.useParams().fieldId} />
    </ReadingPage>
  ),
});
