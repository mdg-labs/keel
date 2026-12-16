import { ArrowDownIcon, ArrowUpIcon, PencilIcon, Trash2Icon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { StatusMark } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { MenuItem, MenuSeparator } from "@/components/ui/menu";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { DuplicateBadge } from "@/features/markers/workspace-markers";
import type { Command_Deserialize, Status_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import { CategorySelect } from "./status-controls";
import { refusalOf } from "./workflow-data";

function MoveButton({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-label={label}
            disabled={disabled}
            onClick={onClick}
            size="icon-sm"
            variant="ghost"
          />
        }
      >
        {children}
      </TooltipTrigger>
      <TooltipPopup>{label}</TooltipPopup>
    </Tooltip>
  );
}

/**
 * One live status of a workflow as a settings row: its mark (colour and category), its name, a
 * category select, buttons to move it up and down and a "…" menu to rename or delete it.
 * `statuses` are all the live statuses in display order and `index` is this one's place in them.
 * A status marked as a duplicate name (`duplicate`) shows the badge and a "Rename…" button that
 * opens the same rename as the menu. A refusal of the core is shown under the name.
 */
export function StatusRow({
  statuses,
  index,
  duplicate,
  onRename,
  onDelete,
}: {
  statuses: readonly Status_Serialize[];
  index: number;
  duplicate: boolean;
  onRename: (status: Status_Serialize) => void;
  onDelete: (status: Status_Serialize) => void;
}) {
  const status = statuses[index];
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [error, setError] = useState<string | null>(null);
  if (!status) return null;

  async function run(next: Command_Deserialize) {
    setError(null);
    try {
      await command.mutateAsync(next);
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  const reorder = (between: [Status_Serialize | undefined, Status_Serialize | undefined]) =>
    void run({
      type: "reorder_status",
      status: status.id,
      between: [between[0]?.id ?? null, between[1]?.id ?? null],
    });

  return (
    <SettingsRow
      control={
        <>
          {duplicate ? (
            <>
              <DuplicateBadge kind="name" />
              <Button disabled={readOnly} onClick={() => onRename(status)} size="xs" variant="outline">
                Rename…
              </Button>
            </>
          ) : null}
          <div className="w-36">
            <CategorySelect
              disabled={readOnly}
              invalid={error !== null}
              label={`Category of ${status.name}`}
              onChange={(category) =>
                void run({ type: "set_status_category", status: status.id, category })
              }
              value={status.category}
            />
          </div>
          <MoveButton
            disabled={readOnly || index === 0}
            label={`Move ${status.name} up`}
            onClick={() => reorder([statuses[index - 2], statuses[index - 1]])}
          >
            <ArrowUpIcon />
          </MoveButton>
          <MoveButton
            disabled={readOnly || index === statuses.length - 1}
            label={`Move ${status.name} down`}
            onClick={() => reorder([statuses[index + 1], statuses[index + 2]])}
          >
            <ArrowDownIcon />
          </MoveButton>
        </>
      }
      description={
        error ? (
          <span className="text-destructive-foreground" role="alert">
            {error}
          </span>
        ) : undefined
      }
      leading={<StatusMark category={status.category} color={status.color} label={status.name} />}
      menu={
        <>
          <MenuItem disabled={readOnly} onClick={() => onRename(status)}>
            <PencilIcon />
            Rename
          </MenuItem>
          <MenuSeparator />
          <MenuItem disabled={readOnly} onClick={() => onDelete(status)} variant="destructive">
            <Trash2Icon />
            Delete
          </MenuItem>
        </>
      }
      menuDisabled={readOnly}
      name={status.name}
    />
  );
}
