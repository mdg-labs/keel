import { useQueryClient } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { NoticeStrip } from "./notice-strip";
import { ReleaseNotesLink } from "./release-notes-link";
import { installUpdate, isUpdaterBusy, useUpdater } from "./updater";

/** Tells that a newer version of Keel exists and offers to install it; nothing until it does. */
export function UpdateNotice() {
  const updater = useUpdater();
  const client = useQueryClient();
  if (!updater.version) return null;
  return (
    <NoticeStrip
      action={
        <Button
          disabled={isUpdaterBusy(updater)}
          onClick={() => void installUpdate(client)}
          size="sm"
          variant="outline"
        >
          Install and restart
        </Button>
      }
      variant="info"
    >
      <strong className="font-medium">Keel {updater.version} is available</strong>{" "}
      <ReleaseNotesLink version={updater.version} />
    </NoticeStrip>
  );
}
