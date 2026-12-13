import { createRoute } from "@tanstack/react-router";
import { FieldList } from "@/features/settings/fields/field-list";
import { FieldPage } from "@/features/settings/fields/field-page";
import { settingsRoute } from "../placeholders";

export const settingsFieldsRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields",
  component: FieldList,
});

export const settingsFieldRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "fields/$fieldId",
  component: () => <FieldPage fieldId={settingsFieldRoute.useParams().fieldId} />,
});
