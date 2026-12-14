import { createRootRoute, Link, type ErrorComponentProps } from "@tanstack/react-router";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { ItemDetailHost } from "@/features/item-detail/host";
import { Shell } from "@/features/shell/layout";
import { ReadingPage } from "@/features/shell/reading-page";
import { ErrorState } from "@/features/shell/states";
import { parseItemSearch } from "./item-search";

/** What a route that throws renders instead of its page, in place of a blank window. */
export function RootError({ error, reset }: ErrorComponentProps) {
  return (
    <ReadingPage>
      <ErrorState
        error={{ message: error instanceof Error ? error.message : String(error) }}
        onRetry={reset}
        title="Something went wrong"
      />
    </ReadingPage>
  );
}

export function NotFound() {
  return (
    <ReadingPage>
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Page not found</EmptyTitle>
          <EmptyDescription>There is nothing at this address.</EmptyDescription>
        </EmptyHeader>
        <Button render={<Link to="/" />} variant="outline">
          Back to start
        </Button>
      </Empty>
    </ReadingPage>
  );
}

/** The frame of every route, and the detail panel of the item the `item` parameter names. */
function Root() {
  return (
    <>
      <Shell />
      <ItemDetailHost />
    </>
  );
}

export const rootRouteOptions = {
  component: Root,
  validateSearch: parseItemSearch,
  errorComponent: RootError,
  notFoundComponent: NotFound,
};

export const rootRoute = createRootRoute(rootRouteOptions);
