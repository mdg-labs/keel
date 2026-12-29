import { useState } from "react";
import { FormError } from "@/components/form-field";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "@/components/ui/dialog";
import { useSwallowShortcuts } from "@/features/shell/use-swallow-shortcuts";
import {
  chooseAnotherBackup,
  dismissRestore,
  type RestoreStep,
  setAsideAndRestore,
  useRestoreStep,
} from "./restore";

function Folders({ folders }: { folders: string[] }) {
  return (
    <ul className="flex flex-col gap-1">
      {folders.map((folder) => (
        <li className="break-all text-muted-foreground text-xs" key={folder}>
          {folder}
        </li>
      ))}
    </ul>
  );
}

const cancel = (label: string, disabled = false) => (
  <DialogClose disabled={disabled} render={<Button variant="outline" />}>
    {label}
  </DialogClose>
);

function Restored({ step }: { step: Extract<RestoreStep, { type: "restored" }> }) {
  const { restored, openFailure } = step;
  const setAside = restored.set_aside.length > 0;
  return (
    <>
      <DialogHeader>
        <DialogTitle>Restored {restored.name ?? "the workspace"}</DialogTitle>
        <DialogDescription>
          {openFailure === null
            ? "The restored workspace is open."
            : "It is listed in the workspace switcher, but could not be opened."}
        </DialogDescription>
      </DialogHeader>
      <DialogPanel>
        <div className="flex flex-col gap-3 text-ui">
          {openFailure === null ? null : <FormError className="break-words">{openFailure}</FormError>}
          {setAside ? (
            <div className="flex flex-col gap-1">
              <p>The previous folder was set aside, not deleted:</p>
              <Folders folders={restored.set_aside} />
            </div>
          ) : null}
          {restored.attachments_in_backup ? null : (
            <p>
              The backup held no attachments, so the restored workspace has none.
              {setAside ? " Those of the previous folder are still in it." : ""}
            </p>
          )}
          {restored.read_only ? (
            <p>A newer version of Keel wrote this workspace, so it opens read-only.</p>
          ) : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose render={<Button />}>Done</DialogClose>
      </DialogFooter>
    </>
  );
}

function Content({ step }: { step: RestoreStep }) {
  switch (step.type) {
    case "idle":
    case "choosing":
      return null;
    case "restoring":
      return (
        <>
          <DialogHeader>
            <DialogTitle>Restoring the backup</DialogTitle>
            <DialogDescription>
              Keel checks the whole file before it writes anything.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            {cancel("Cancel", true)}
            <Button loading>Restore</Button>
          </DialogFooter>
        </>
      );
    case "exists":
      return (
        <>
          <DialogHeader>
            <DialogTitle>{step.name ?? "This workspace"} already exists</DialogTitle>
            <DialogDescription>
              Its folder is set aside, not deleted, and the backup takes its place.
            </DialogDescription>
          </DialogHeader>
          <DialogPanel>
            <div className="flex flex-col gap-2 text-ui">
              <Folders folders={step.folders} />
              <p>Nothing is merged: what changed after the backup is only in the folder set aside.</p>
            </div>
          </DialogPanel>
          <DialogFooter>
            {cancel("Cancel")}
            <Button onClick={setAsideAndRestore}>Set aside and restore</Button>
          </DialogFooter>
        </>
      );
    case "in_use":
      return (
        <>
          <DialogHeader>
            <DialogTitle>Another program has the workspace open</DialogTitle>
            <DialogDescription>
              Close other Keel windows and any running keel or keel-mcp, such as an agent session
              that uses Keel, then try again.
            </DialogDescription>
          </DialogHeader>
          <DialogPanel>
            <FormError className="break-words">{step.message}</FormError>
          </DialogPanel>
          <DialogFooter>
            {cancel("Cancel")}
            <Button onClick={setAsideAndRestore}>Try again</Button>
          </DialogFooter>
        </>
      );
    case "failed":
      return (
        <>
          <DialogHeader>
            <DialogTitle>The restore reported an error</DialogTitle>
          </DialogHeader>
          <DialogPanel>
            <FormError className="break-words">{step.reason}</FormError>
          </DialogPanel>
          <DialogFooter>
            {cancel("Close")}
            <Button onClick={chooseAnotherBackup}>Choose another file…</Button>
          </DialogFooter>
        </>
      );
    case "restored":
      return <Restored step={step} />;
  }
}

/**
 * The dialog of a restore from the moment a file is chosen: the wait, the question before a
 * workspace is set aside, and what there is to tell about the answer. It cannot be closed and lets
 * no Ctrl or Meta shortcut through while the restore runs.
 */
export function RestoreDialog() {
  const step = useRestoreStep();
  const restoring = step.type === "restoring";
  useSwallowShortcuts(restoring);
  const open = step.type !== "idle" && step.type !== "choosing";
  // What was on show last stays while the dialog fades out.
  const [last, setLast] = useState(step);
  if (open && last !== step) setLast(step);

  return (
    <Dialog
      onOpenChange={(next) => {
        if (!next) dismissRestore();
      }}
      open={open}
    >
      <DialogPopup closeProps={{ disabled: restoring }}>
        <Content step={open ? step : last} />
      </DialogPopup>
    </Dialog>
  );
}
