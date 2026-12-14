import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import type { SyncProvider } from "@/lib/bindings.gen";
import { useDataDirHazard } from "@/lib/use-core";
import { dismissSyncWarning, readDismissedSyncWarnings } from "./device-state";
import { NoticeStrip } from "./notice-strip";

const PROVIDER_NAMES: Record<SyncProvider, string> = {
  one_drive: "OneDrive",
  dropbox: "Dropbox",
};

/**
 * Warns that the data folder lies inside a OneDrive or Dropbox folder (open question Q22), where
 * the sync tool can corrupt or duplicate the workspace files. The warning can be dismissed for
 * that synced folder; it stays dismissed for the current run and, when storage works, is
 * remembered on this device. While the check runs, when it finds nothing and when it fails
 * (logged to the console), nothing is shown.
 */
export function SyncedFolderBanner() {
  const hazard = useDataDirHazard();
  const [dismissed, setDismissed] = useState(readDismissedSyncWarnings);

  useEffect(() => {
    if (hazard.isError) console.error("Could not check the data folder:", hazard.error);
  }, [hazard.isError, hazard.error]);

  const folder = hazard.data;
  if (!folder || dismissed.includes(folder.root)) return null;
  const provider = PROVIDER_NAMES[folder.provider];

  return (
    <NoticeStrip
      action={
        <Button
          onClick={() => {
            dismissSyncWarning(folder.root);
            setDismissed((current) =>
              current.includes(folder.root) ? current : [...current, folder.root],
            );
          }}
          size="sm"
          variant="outline"
        >
          Dismiss
        </Button>
      }
    >
      <strong className="font-medium">Your data folder is in a synced folder</strong>{" "}
      <span className="text-muted-foreground">
        Keel keeps its workspaces in a folder inside your {provider} folder, {folder.root}.{" "}
        {provider} can corrupt or duplicate the workspace files while it syncs them.
      </span>{" "}
      <span className="text-muted-foreground">
        To move the data, close Keel, move the data folder out of {provider}, and set the{" "}
        <code>KEEL_DATA_DIR</code> environment variable to its new path.
      </span>
    </NoticeStrip>
  );
}
