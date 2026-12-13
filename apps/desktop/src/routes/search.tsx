import { createRoute, useNavigate } from "@tanstack/react-router";
import { SearchPage } from "@/features/search/search-page";
import { parseSearchParams } from "@/features/search/search-params";
import { rootRoute } from "./root";

/** The search page: the text, the project it is limited to and the open item are in the URL. */
function SearchRoute() {
  const search = searchRoute.useSearch();
  const navigate = useNavigate({ from: searchRoute.fullPath });
  return (
    <SearchPage
      onOpenItem={(item) => void navigate({ search: (previous) => ({ ...previous, item }) })}
      onProjectChange={(project) =>
        void navigate({ search: (previous) => ({ ...previous, project }), replace: true })
      }
      onQueryChange={(q) =>
        void navigate({ search: (previous) => ({ ...previous, q: q === "" ? undefined : q }), replace: true })
      }
      projectId={search.project}
      text={search.q ?? ""}
    />
  );
}

export const searchRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/search",
  validateSearch: parseSearchParams,
  component: SearchRoute,
});
