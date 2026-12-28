import { useQueryClient } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { backUpWorkspace, useBackup } from "@/features/workspaces/backup";
import type { WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";

/** Backs the open workspace up to a file; a read-only workspace backs up too. */
export function BackupRow() {
  const client = useQueryClient();
  const { running, failure } = useBackup();
  // Read, not observed: another workspace is another page, since a switch goes to the start page.
  const workspace = client.getQueryData<WorkspaceInfo_Serialize>(WORKSPACE_INFO_KEY)?.workspace.id;
  const failed = failure !== null && failure.workspace === workspace ? failure.reason : null;
  return (
    <SettingsRow
      control={
        <Button
          loading={running}
          onClick={() => void backUpWorkspace(client)}
          size="sm"
          variant="outline"
        >
          Back up now…
        </Button>
      }
      description={
        failed === null ? (
          "One file with the workspace, its history and its attachments."
        ) : (
          <span className="break-words text-destructive-foreground" role="alert">
            The backup failed. {failed}
          </span>
        )
      }
      name="Backup"
    />
  );
}
