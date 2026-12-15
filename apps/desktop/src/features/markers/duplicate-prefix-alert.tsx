import { TriangleAlertIcon } from "lucide-react";
import { useState } from "react";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { KeyPrefixDialog } from "@/features/projects/key-prefix-dialog";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useDuplicateMarkers } from "./workspace-markers";

/**
 * The alert in the header of a project whose key prefix an earlier project has, with the button
 * that opens the dialog to change it. Nothing is shown while the markers load, when they could
 * not be read (the sidebar says so), or when the project has no marker.
 */
export function DuplicatePrefixAlert({ project }: { project: Node_Serialize }) {
  const { prefixes } = useDuplicateMarkers();
  const readOnly = useReadOnly();
  const [changing, setChanging] = useState(false);
  if (!prefixes.has(project.id)) return null;
  return (
    <>
      <Alert variant="warning">
        <TriangleAlertIcon />
        <AlertTitle>Duplicate key prefix</AlertTitle>
        <AlertDescription>
          An earlier project has the same key prefix, {project.key}. Nothing was changed; choose
          another prefix for this project to clear the marker.
        </AlertDescription>
        <AlertAction>
          <Button disabled={readOnly} onClick={() => setChanging(true)} size="sm" variant="outline">
            Change key prefix…
          </Button>
        </AlertAction>
      </Alert>
      {changing ? <KeyPrefixDialog onClose={() => setChanging(false)} project={project} /> : null}
    </>
  );
}
