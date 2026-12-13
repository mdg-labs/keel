import { NameDialog } from "./name-dialog";
import { useRenameWorkspace } from "./use-workspaces";

/** The "Rename workspace" dialog for the open workspace; the core refuses a read-only one. */
export function RenameWorkspaceDialog({
  open,
  onOpenChange,
  currentName,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  currentName: string;
}) {
  const rename = useRenameWorkspace();
  return (
    <NameDialog
      description="The name is shown in the sidebar and in the list of workspaces."
      initialName={currentName}
      onOpenChange={onOpenChange}
      onSubmit={async (name) => {
        await rename.mutateAsync(name);
        onOpenChange(false);
      }}
      open={open}
      submitLabel="Rename"
      title="Rename workspace"
    />
  );
}
