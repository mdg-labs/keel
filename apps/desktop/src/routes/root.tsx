import { createRootRoute, Link, type ErrorComponentProps } from "@tanstack/react-router";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Shell } from "@/features/shell/layout";
import { ErrorState } from "@/features/shell/states";

/** What a route that throws renders instead of its page, in place of a blank window. */
export function RootError({ error, reset }: ErrorComponentProps) {
  return (
    <ErrorState
      error={{ message: error instanceof Error ? error.message : String(error) }}
      onRetry={reset}
      title="Something went wrong"
    />
  );
}

export function NotFound() {
  return (
    <Empty>
      <EmptyHeader>
        <EmptyTitle>Page not found</EmptyTitle>
        <EmptyDescription>There is nothing at this address.</EmptyDescription>
      </EmptyHeader>
      <Button render={<Link to="/" />} variant="outline">
        Back to start
      </Button>
    </Empty>
  );
}

export const rootRouteOptions = {
  component: Shell,
  errorComponent: RootError,
  notFoundComponent: NotFound,
};

export const rootRoute = createRootRoute(rootRouteOptions);
