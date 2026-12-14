import { createRoute } from "@tanstack/react-router";
import { FieldList } from "@/features/settings/fields/field-list";
import { FieldPage } from "@/features/settings/fields/field-page";
import { PageHeader } from "@/features/shell/header-bar";
import { settingsRoute } from "../placeholders";

export const settingsFieldsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields",
  component: () => (
    <>
      <PageHeader heading={false} name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
      <FieldList />
    </>
  ),
});

export const settingsFieldRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields/$fieldId",
  component: () => (
    <>
      <PageHeader heading={false} name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
      <FieldPage fieldId={settingsFieldRoute.useParams().fieldId} />
    </>
  ),
});
