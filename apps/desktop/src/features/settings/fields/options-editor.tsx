import { ArrowDownIcon, ArrowUpIcon, ListIcon, PencilIcon, PlusIcon, Trash2Icon } from "lucide-react";
import { type FormEvent, type ReactNode, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MenuItem, MenuSeparator } from "@/components/ui/menu";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { EmptyState } from "@/features/shell/states";
import type {
  Command_Deserialize,
  FieldDef_Serialize,
  FieldOption_Serialize,
} from "@/lib/bindings.gen";
import { isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import { DeleteDialog } from "./delete-dialog";
import { liveOptions } from "./field-data";

function Refusal({ text }: { text: string }) {
  return (
    <p className="text-destructive-foreground text-xs" role="alert">
      {text}
    </p>
  );
}

/** A ghost icon button with the tooltip that names it. */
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
 * One live option of a select field: its name, buttons to move it up and down and a "…" menu to
 * rename or delete it. `options` are all the live options in display order and `index` is this
 * one's place in them. A refusal of the core is shown under the name; editing the name in the
 * rename form clears it.
 */
function OptionRow({
  field,
  options,
  index,
  onDelete,
}: {
  field: FieldDef_Serialize;
  options: readonly FieldOption_Serialize[];
  index: number;
  onDelete: (option: FieldOption_Serialize) => void;
}) {
  const option = options[index];
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!option) return null;

  async function run(next: Command_Deserialize): Promise<boolean> {
    setError(null);
    try {
      await command.mutateAsync(next);
      return true;
    } catch (failure) {
      setError(refusalOf(failure));
      return false;
    }
  }

  const reorder = (between: [FieldOption_Serialize | undefined, FieldOption_Serialize | undefined]) =>
    void run({
      type: "reorder_field_option",
      field: field.id,
      option: option.id,
      between: [between[0]?.id ?? null, between[1]?.id ?? null],
    });

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!option || editing === null) return;
    if (await run({ type: "rename_field_option", field: field.id, option: option.id, name: editing })) {
      setEditing(null);
    }
  }

  if (editing !== null) {
    return (
      <li className="flex min-h-11 flex-col justify-center gap-1 px-4 py-2">
        <form className="flex items-center gap-2" onSubmit={(event) => void save(event)}>
          <Input
            aria-label="Option name"
            autoFocus
            onChange={(event) => {
              setEditing(event.target.value);
              setError(null);
            }}
            readOnly={command.isPending}
            value={editing}
          />
          <Button disabled={command.isPending} size="sm" type="submit">
            Save
          </Button>
          <Button
            onClick={() => {
              setError(null);
              setEditing(null);
            }}
            size="sm"
            type="button"
            variant="outline"
          >
            Cancel
          </Button>
        </form>
        {error ? <Refusal text={error} /> : null}
      </li>
    );
  }

  return (
    <SettingsRow
      control={
        <>
          <MoveButton
            disabled={readOnly || index === 0}
            label={`Move ${option.name} up`}
            onClick={() => reorder([options[index - 2], options[index - 1]])}
          >
            <ArrowUpIcon />
          </MoveButton>
          <MoveButton
            disabled={readOnly || index === options.length - 1}
            label={`Move ${option.name} down`}
            onClick={() => reorder([options[index + 1], options[index + 2]])}
          >
            <ArrowDownIcon />
          </MoveButton>
        </>
      }
      description={
        error ? (
          <span className="block text-destructive-foreground" role="alert">
            {error}
          </span>
        ) : undefined
      }
      menu={
        <>
          <MenuItem
            disabled={readOnly}
            onClick={() => {
              setError(null);
              setEditing(option.name);
            }}
          >
            <PencilIcon />
            Rename…
          </MenuItem>
          <MenuSeparator />
          <MenuItem disabled={readOnly} onClick={() => onDelete(option)} variant="destructive">
            <Trash2Icon />
            Delete option
          </MenuItem>
        </>
      }
      menuDisabled={readOnly}
      name={option.name}
    />
  );
}

/**
 * The row that adds an option last; a refusal of the core shows under the input, and editing the
 * input clears it. The input is
 * cleared after an add, and after one whose outcome is not known, only while it still holds the
 * name that was sent, so that the next name typed while the add runs stays.
 */
function AddOptionRow({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    const sent = name;
    try {
      await command.mutateAsync({ type: "add_field_option", field: field.id, name: sent, after: null });
      setName((current) => (current === sent ? "" : current));
    } catch (failure) {
      if (!isOutcomeUnknown(failure)) {
        setError(refusalOf(failure));
        return;
      }
      // The option may be there, so Enter does not send it again.
      setName((current) => (current === sent ? "" : current));
      setError(`It is not known whether "${sent}" was added: ${failure.message}`);
    }
  }

  return (
    <li className="px-4 py-2">
      <form className="flex flex-col gap-1" noValidate onSubmit={(event) => void submit(event)}>
        <div className="flex items-center gap-2">
          <Input
            aria-invalid={error !== null || undefined}
            aria-label="New option name"
            disabled={readOnly}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
            value={name}
          />
          <Button disabled={command.isPending || readOnly} size="sm" type="submit" variant="outline">
            <PlusIcon />
            Add option
          </Button>
        </div>
        {error ? <Refusal text={error} /> : null}
      </form>
    </li>
  );
}

/**
 * The "Options" section of a select field: the live options in order, with the controls to
 * rename, reorder and delete them, and a row that adds one last. A deleted option stays on the
 * items that hold it and cannot be chosen again.
 */
export function OptionsEditor({ field }: { field: FieldDef_Serialize }) {
  const options = liveOptions(field);
  const [deleting, setDeleting] = useState<FieldOption_Serialize | null>(null);

  return (
    <>
      <SettingsSection
        description="Items choose from these, in this order. An option that is deleted stays on the items that hold it."
        title="Options"
      >
        {options.length === 0 ? (
          <li>
            <EmptyState
              description="Add the first option below."
              icon={ListIcon}
              size="compact"
              title="No options yet"
            />
          </li>
        ) : (
          options.map((option, index) => (
            <OptionRow field={field} index={index} key={option.id} onDelete={setDeleting} options={options} />
          ))
        )}
        <AddOptionRow field={field} />
      </SettingsSection>
      {deleting ? (
        <DeleteDialog
          command={{ type: "delete_field_option", field: field.id, option: deleting.id }}
          confirmLabel="Delete option"
          description="Items that hold this option keep it and show it as deleted, and this cannot be undone."
          onClose={() => setDeleting(null)}
          title={`Delete option "${deleting.name}"?`}
        />
      ) : null}
    </>
  );
}
