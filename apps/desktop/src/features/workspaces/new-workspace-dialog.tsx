import { NameDialog } from "./name-dialog";
import { useCreateWorkspace } from "./use-workspaces";

/** The "New workspace" dialog: names a workspace, creates it in the data folder and opens it. */
export function NewWorkspaceDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const create = useCreateWorkspace();
  return (
    <NameDialog
      description="The new workspace starts empty, with you as its first person, and opens right away."
      onOpenChange={onOpenChange}
      onSubmit={async (name) => {
        await create.mutateAsync(name);
        onOpenChange(false);
      }}
      open={open}
      submitLabel="Create workspace"
      title="New workspace"
    />
  );
}
