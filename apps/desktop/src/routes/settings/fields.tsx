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
      <PageHeader name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
      <FieldList />
    </>
  ),
});

/** The field page names itself in the header bar: it reads the field the heading shows. */
export const settingsFieldRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields/$fieldId",
  component: () => <FieldPage fieldId={settingsFieldRoute.useParams().fieldId} />,
});
