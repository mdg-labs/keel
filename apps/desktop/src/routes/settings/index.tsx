import { createRoute } from "@tanstack/react-router";
import { ListPlusIcon, UsersIcon, WorkflowIcon } from "lucide-react";
import { BrandPicker } from "@/components/brand-picker";
import { ThemeSwitch } from "@/components/theme-switch";
import { AboutSection } from "@/features/settings/about-section";
import { BackupRow } from "@/features/settings/backup-row";
import { ExportRow } from "@/features/settings/export-row";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { PageHeader } from "@/features/shell/header-bar";
import { settingsRoute } from "../placeholders";

/** General settings: how Keel looks on this device, and where each other group of settings is. */
function SettingsIndex() {
  return (
    <>
      <PageHeader name="General" parent={{ name: "Settings", to: "/settings" }} />
      <SettingsPage
        description="How Keel looks on this device, and where the other settings are."
        title="General"
      >
        <SettingsSection
          description="Both choices are kept on this device and apply to the whole app."
          title="Appearance"
        >
          <SettingsRow
            control={<ThemeSwitch />}
            description="Light, dark, or the setting of your system."
            name="Theme"
          />
          <SettingsRow
            control={<BrandPicker />}
            description="The colour of the current item, primary buttons and focus."
            name="Brand colour"
          />
        </SettingsSection>
        <SettingsSection
          description="The open workspace: its backup, and the settings of all its projects."
          title="Workspace"
        >
          <BackupRow />
          <ExportRow />
          <SettingsRow
            description="Statuses and the workflows projects follow."
            leading={<WorkflowIcon />}
            name="Workflows"
            to="/settings/workflows"
          />
          <SettingsRow
            description="The fields items can hold, and which projects have them."
            leading={<ListPlusIcon />}
            name="Custom fields"
            to="/settings/fields"
          />
          <SettingsRow
            description="The people of the workspace, and who you are."
            leading={<UsersIcon />}
            name="People"
            to="/settings/people"
          />
        </SettingsSection>
        <AboutSection />
      </SettingsPage>
    </>
  );
}

export const settingsIndexRoute = createRoute({
  getParentRoute: () => settingsRoute,
  path: "/",
  component: SettingsIndex,
});
