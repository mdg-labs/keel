import { useQueryClient } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import {
  exportToFile,
  useExportFailure,
  useIsExporting,
  WORKSPACE_EXPORT,
} from "@/features/projects/export";
import { SettingsRow } from "@/features/settings/layout/settings-row";

/** Exports the open workspace as JSON; a read-only workspace exports too. */
export function ExportRow() {
  const client = useQueryClient();
  const isExporting = useIsExporting();
  const failed = useExportFailure(WORKSPACE_EXPORT);
  return (
    <SettingsRow
      control={
        <Button
          loading={isExporting(WORKSPACE_EXPORT)}
          onClick={() => void exportToFile(client, WORKSPACE_EXPORT)}
          size="sm"
          variant="outline"
        >
          Export workspace as JSON…
        </Button>
      }
      description={
        failed === null ? (
          "Everything that is not deleted, in one file for other tools to read. It is not a backup."
        ) : (
          <span className="break-words text-destructive-foreground" role="alert">
            The export failed. {failed}
          </span>
        )
      }
      name="Export"
    />
  );
}
