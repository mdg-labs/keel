import { BookmarkPlusIcon } from "lucide-react";
import { type FormEvent, useState } from "react";
import { FormError, FormField, GROUP_LABEL } from "@/components/form-field";
import { usePendingDialog } from "@/components/pending-dialog";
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
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { Radio, RadioGroup } from "@/components/ui/radio-group";
import { localToday } from "@/features/filters/ast";
import { OptionRow } from "@/features/filters/condition-editors";
import { ToolbarButton, ToolbarTip } from "@/features/filters/toolbar-control";
import type { ProjectView } from "@/features/shell/device-state";
import type { Node_Serialize, ViewId, ViewScope } from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useViewCommand } from "./use-views";
import { type ViewState, viewParts } from "./view-state";

const WORKSPACE = "workspace";
const PROJECT = "project";

function SaveForm({
  project,
  kind,
  state,
  pending,
  setPending,
  onSaved,
}: {
  project: Node_Serialize;
  kind: ProjectView;
  state: ViewState;
  pending: boolean;
  setPending: (pending: boolean) => void;
  onSaved: (id: ViewId | null) => void;
}) {
  const command = useViewCommand();
  const [name, setName] = useState("");
  const [scope, setScope] = useState<typeof WORKSPACE | typeof PROJECT>(PROJECT);
  const [missing, setMissing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const trimmed = name.trim();
    setMissing(trimmed === "");
    setFailure(null);
    if (trimmed === "") return;
    const chosen: ViewScope =
      scope === WORKSPACE ? { type: "workspace" } : { type: "project", project: project.id };
    setPending(true);
    try {
      const done = await command.run({
        type: "create_view",
        name: trimmed,
        kind,
        scope: chosen,
        ...viewParts(state, localToday()),
      });
      if (!done) return;
      onSaved(done.created.find((entity) => entity.type === "view")?.id ?? null);
    } catch (error) {
      // The view may be there, so the form does not offer it again (`execute` says why).
      if (isOutcomeUnknown(error)) {
        onSaved(null);
        return;
      }
      setFailure(error instanceof Error ? error.message : String(error));
    } finally {
      setPending(false);
    }
  }

  return (
    <Form className="contents" noValidate onSubmit={(event) => void submit(event)}>
      <DialogPanel>
        <div className="flex flex-col gap-4">
          <FormField error={missing ? "Enter a name." : undefined} label="Name">
            <Input
              aria-invalid={missing}
              aria-label="Name"
              autoFocus
              onChange={(event) => {
                setName(event.target.value);
                setMissing(false);
                setFailure(null);
              }}
              value={name}
            />
          </FormField>
          <fieldset className="flex flex-col gap-1">
            <legend className={GROUP_LABEL}>Available in</legend>
            <RadioGroup
              aria-label="Available in"
              onValueChange={(value) => setScope(value === WORKSPACE ? WORKSPACE : PROJECT)}
              value={scope}
            >
              <OptionRow control={<Radio value={PROJECT} />}>This project, {project.title}</OptionRow>
              <OptionRow control={<Radio value={WORKSPACE} />}>Every project in the workspace</OptionRow>
            </RadioGroup>
          </fieldset>
          {failure ? <FormError>{failure}</FormError> : null}
        </div>
      </DialogPanel>
      <DialogFooter>
        <DialogClose disabled={pending} render={<Button variant="outline" />}>
          Cancel
        </DialogClose>
        <Button disabled={pending} type="submit">
          Save view
        </Button>
      </DialogFooter>
    </Form>
  );
}

function SaveViewDialog({
  project,
  kind,
  state,
  onClose,
  onSaved,
}: {
  project: Node_Serialize;
  kind: ProjectView;
  state: ViewState;
  onClose: () => void;
  onSaved: (id: ViewId | null) => void;
}) {
  const { pending, setPending, onOpenChange } = usePendingDialog((open) => {
    if (!open) onClose();
  });
  return (
    <Dialog onOpenChange={onOpenChange} open>
      <DialogPopup closeProps={{ disabled: pending }}>
        <DialogHeader>
          <DialogTitle>Save view</DialogTitle>
          <DialogDescription>
            {kind === "list"
              ? "Keeps the filter, sort and grouping that are on screen under a name."
              : "Keeps the filter that is on screen under a name."}
          </DialogDescription>
        </DialogHeader>
        <SaveForm
          kind={kind}
          onSaved={(id) => {
            onSaved(id);
            onClose();
          }}
          pending={pending}
          project={project}
          setPending={setPending}
          state={state}
        />
      </DialogPopup>
    </Dialog>
  );
}

/**
 * The "Save view" control of the toolbar: it asks for a name and for who can see the view (this
 * project, or every one), and sends the kind of the page and the state on screen to the core (the
 * state of the board, the calendar and the Gantt chart is their filter alone, see `stateOfSearch`).
 * `onSaved` gets the ID of the new view. A read-only workspace cannot save one.
 */
export function SaveViewButton({
  project,
  kind,
  state,
  onSaved,
}: {
  project: Node_Serialize;
  kind: ProjectView;
  state: ViewState;
  onSaved: (id: ViewId | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const readOnly = useReadOnly();
  return (
    <>
      <ToolbarTip
        tip={kind === "list" ? "Save the filter, sort and grouping as a view" : "Save the filter as a view"}
        trigger={<ToolbarButton disabled={readOnly} onClick={() => setOpen(true)} />}
      >
        <BookmarkPlusIcon className="size-3.5" />
        Save view
      </ToolbarTip>
      {open ? (
        <SaveViewDialog
          kind={kind}
          onClose={() => setOpen(false)}
          onSaved={onSaved}
          project={project}
          state={state}
        />
      ) : null}
    </>
  );
}
