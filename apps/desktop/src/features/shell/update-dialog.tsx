import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import {
  describeFailure,
  dismissUpdateFailure,
  installUpdate,
  type UpdateActivity,
  useUpdater,
} from "./updater";

const megabytes = (bytes: number) => (bytes / 1_000_000).toFixed(1);

/** How far a download is: its percentage when the size is known, and what to say of it. */
function downloadProgress({ received, total }: Extract<UpdateActivity, { type: "downloading" }>) {
  return {
    percent: total ? Math.min(100, Math.round((received / total) * 100)) : null,
    text: total ? `${megabytes(received)} of ${megabytes(total)} MB` : `${megabytes(received)} MB`,
  };
}

/**
 * What an installation is doing, from the download to the restart. It is modal, cannot be closed
 * and lets no Ctrl or Meta shortcut through while it runs, so that nothing is typed into a window
 * that is about to be replaced; a failure stays until it is closed or tried again.
 */
export function UpdateDialog() {
  const { version, activity } = useUpdater();
  const client = useQueryClient();
  const working = activity.type === "downloading" || activity.type === "installing";
  const open = working || (activity.type === "failed" && activity.stage !== "check");
  // The palette (Ctrl K) and the sidebar of a narrow window (Ctrl B) open over a modal dialog.
  useEffect(() => {
    if (!working) return;
    const swallow = (event: KeyboardEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      event.stopPropagation();
    };
    // On the window in the capture phase, ahead of every other listener.
    window.addEventListener("keydown", swallow, true);
    return () => window.removeEventListener("keydown", swallow, true);
  }, [working]);
  // What was on show last stays while the dialog fades out.
  const [last, setLast] = useState(activity);
  if (open && last !== activity) setLast(activity);
  const shown = open ? activity : last;
  const failed = shown.type === "failed" && shown.stage !== "check" ? shown : null;
  const progress = shown.type === "downloading" ? downloadProgress(shown) : null;

  return (
    <Dialog
      onOpenChange={(next) => {
        if (!next && failed) dismissUpdateFailure();
      }}
      open={open}
    >
      <DialogPopup showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>{failed ? "The update failed" : `Updating to Keel ${version}`}</DialogTitle>
          <DialogDescription>
            {failed
              ? describeFailure(failed.stage, failed.reason)
              : progress
                ? "Keel restarts when the download is done."
                : "Installing. Keel restarts in a moment."}
          </DialogDescription>
        </DialogHeader>
        {failed ? (
          <DialogPanel>
            <p className="break-words text-destructive-foreground text-sm">{failed.reason}</p>
          </DialogPanel>
        ) : progress ? (
          <DialogPanel className="flex flex-col gap-2">
            {progress.percent !== null ? (
              <Progress aria-label="Download progress" value={progress.percent} />
            ) : null}
            <p className="text-muted-foreground text-sm tabular-nums">{progress.text}</p>
          </DialogPanel>
        ) : null}
        {failed ? (
          <DialogFooter>
            <Button onClick={dismissUpdateFailure} variant="outline">
              Close
            </Button>
            <Button onClick={() => void installUpdate(client)}>Try again</Button>
          </DialogFooter>
        ) : null}
      </DialogPopup>
    </Dialog>
  );
}
