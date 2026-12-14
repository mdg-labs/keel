import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { useReadOnly } from "@/lib/read-only";

/** Tells that the open workspace can be read and not changed; nothing for a writable one. */
export function ReadOnlyBanner() {
  if (!useReadOnly()) return null;
  return (
    <Alert variant="warning">
      <AlertTitle>This workspace is read-only</AlertTitle>
      <AlertDescription>
        It was written by a newer version of Keel. You can read it here; changes are refused.
      </AlertDescription>
    </Alert>
  );
}
