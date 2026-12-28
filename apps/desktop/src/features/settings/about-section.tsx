import { AppVersion } from "@/components/app-version";
import { Button } from "@/components/ui/button";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { ReleaseNotesLink } from "@/features/shell/release-notes-link";
import {
  checkForUpdates,
  describeFailure,
  isUpdaterBusy,
  type UpdaterState,
  useUpdater,
} from "@/features/shell/updater";

function status({ enabled, version, activity }: UpdaterState) {
  if (activity.type === "checking") return "Checking for updates…";
  if (activity.type === "failed") {
    return (
      <span className="text-destructive-foreground">
        {describeFailure(activity.stage, activity.reason)}{" "}
        <span className="break-all">{activity.reason}</span>
      </span>
    );
  }
  if (enabled === false) return "This build of Keel does not check for updates.";
  if (version) {
    return (
      <>
        Keel {version} is available. <ReleaseNotesLink version={version} />
      </>
    );
  }
  if (activity.type === "up_to_date") return "Keel is up to date.";
  return "Keel asks GitHub for a newer release when it starts.";
}

/** The installed version, and whether there is a newer one. */
export function AboutSection() {
  const updater = useUpdater();
  return (
    <SettingsSection description="This installation of Keel." title="About">
      <SettingsRow control={<AppVersion />} name="Version" />
      <SettingsRow
        control={
          <Button
            disabled={updater.enabled === false || isUpdaterBusy(updater)}
            loading={updater.activity.type === "checking"}
            onClick={() => void checkForUpdates()}
            size="sm"
            variant="outline"
          >
            Check for updates
          </Button>
        }
        description={<span role="status">{status(updater)}</span>}
        name="Updates"
      />
    </SettingsSection>
  );
}
