import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import type { CoreError } from "@/lib/core";

export function Loading({ label }: { label: string }) {
  return (
    <p className="flex items-center gap-2 text-muted-foreground text-sm">
      <Spinner aria-label={label} />
      {label}
    </p>
  );
}

/** A failed read or write, with its message and, when the caller can ask again, a retry. */
export function ErrorState({
  title,
  error,
  onRetry,
}: {
  title: string;
  error: Pick<CoreError, "message">;
  onRetry?: () => void;
}) {
  return (
    <Alert variant="error">
      <AlertTitle>{title}</AlertTitle>
      <AlertDescription>
        <p>{error.message}</p>
        {onRetry ? (
          <Button onClick={onRetry} size="sm" variant="outline">
            Try again
          </Button>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}
