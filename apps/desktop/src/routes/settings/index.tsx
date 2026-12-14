import { createRoute, Link } from "@tanstack/react-router";
import { PageHeader } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { settingsRoute } from "../placeholders";

/** The settings page: where each group of settings is reached from. */
function SettingsIndex() {
  return (
    <ReadingPage>
      <PageHeader name="Settings" />
      <ul className="flex flex-col gap-2 text-sm">
        <li>
          <Link className="font-medium underline-offset-4 hover:underline" to="/settings/workflows">
            Workflows
          </Link>
          <p className="text-muted-foreground">Statuses and the workflows projects follow.</p>
        </li>
        <li>
          <Link className="font-medium underline-offset-4 hover:underline" to="/settings/fields">
            Custom fields
          </Link>
          <p className="text-muted-foreground">
            The fields items can hold, and which projects have them.
          </p>
        </li>
        <li>
          <Link className="font-medium underline-offset-4 hover:underline" to="/settings/people">
            People
          </Link>
          <p className="text-muted-foreground">The people of the workspace, and who you are.</p>
        </li>
      </ul>
    </ReadingPage>
  );
}

export const settingsIndexRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "/",
  component: SettingsIndex,
});
