import { SearchIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { useItemLookups } from "@/features/items/lookups";
import { ErrorState, Loading } from "@/features/shell/states";
import { useCoreQuery } from "@/lib/use-core";
import { ProjectScope } from "./project-scope";
import { LoadingResults, SearchResults } from "./search-results";
import { clipSearchText, MAX_SEARCH_TEXT_CHARS } from "./search-params";
import { useSearchPages } from "./use-search";

/** How long the text rests before it is searched for. */
export const SEARCH_DEBOUNCE_MS = 300;

const HINT = "Every word must match, and words match by prefix: “sto” finds “storage”.";

/**
 * The search page: a text box, an optional project, and the matches in the order the core ranks
 * them. The text and the project are the caller's (the route keeps them in the URL); `onQueryChange`
 * is called once the typing has rested, with the text as typed.
 */
export function SearchPage({
  text,
  projectId,
  onQueryChange,
  onProjectChange,
  onOpenItem,
  pageSize,
}: {
  text: string;
  projectId: string | undefined;
  onQueryChange: (text: string) => void;
  onProjectChange: (projectId: string | undefined) => void;
  onOpenItem: (id: string) => void;
  pageSize?: number;
}) {
  const [draft, setDraft] = useState(text);
  const [cut, setCut] = useState(false);
  // The text the caller was last told, or last gave: what the draft is compared with.
  const reported = useRef(text);
  // The latest callback, so that a caller that makes a new one on every render does not restart the wait.
  const report = useRef(onQueryChange);
  useEffect(() => {
    report.current = onQueryChange;
  }, [onQueryChange]);

  // A text that comes from elsewhere (a link, the back button) replaces what is in the box.
  useEffect(() => {
    if (text === reported.current) return;
    reported.current = text;
    setDraft(text);
    setCut(false);
  }, [text]);

  useEffect(() => {
    if (draft === reported.current) return;
    const timer = window.setTimeout(() => {
      reported.current = draft;
      report.current(draft);
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [draft]);

  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const lookups = useItemLookups();
  // A project that is not (or no longer) there limits nothing, so it never hides every match.
  const scope = projects.data?.some((project) => project.id === projectId) ? projectId : undefined;
  const searching = text.trim() !== "";
  const search = useSearchPages(text, scope, searching && projects.isSuccess, pageSize);
  const projectNames = useMemo(
    () => new Map((projects.data ?? []).map((project) => [project.id, project.title])),
    [projects.data],
  );

  let results;
  if (!searching) {
    results = (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Search the workspace</EmptyTitle>
          <EmptyDescription>Type to find items by their title or description.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  } else if (projects.isError) {
    results = (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The projects could not be loaded"
      />
    );
  } else if (lookups.error) {
    results = (
      <ErrorState
        error={lookups.error}
        onRetry={lookups.refetch}
        title="The statuses could not be loaded"
      />
    );
  } else if (search.isError && search.data === undefined) {
    results = (
      <ErrorState
        error={search.error}
        onRetry={() => void search.refetch()}
        title="The search failed"
      />
    );
  } else if (search.data === undefined || lookups.isPending) {
    results = projects.isPending ? <Loading label="Searching" /> : <LoadingResults />;
  } else if (search.rows.length === 0 && search.total === 0) {
    results = (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Nothing found</EmptyTitle>
          <EmptyDescription>No item has a word that begins with each of your words.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  } else {
    results = (
      <SearchResults
        onOpenItem={onOpenItem}
        projectNames={projectNames}
        search={search}
        statuses={lookups.statuses}
      />
    );
  }

  return (
    <section className="flex flex-col gap-4">
      <h1 className="font-heading font-semibold text-xl">Search</h1>
      <div className="flex flex-col gap-2">
        <div className="flex flex-col gap-2 sm:flex-row">
          <div className="relative flex-1">
            <SearchIcon
              aria-hidden
              className="pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              aria-describedby="search-hint"
              aria-label="Search items"
              autoFocus
              className="[&_input]:ps-8"
              onChange={(event) => {
                const next = clipSearchText(event.target.value);
                setCut(next !== event.target.value);
                setDraft(next);
              }}
              placeholder="Search items"
              type="search"
              value={draft}
            />
          </div>
          <ProjectScope
            onChange={onProjectChange}
            projects={projects.data ?? []}
            value={scope}
          />
        </div>
        <p className="text-muted-foreground text-sm" id="search-hint">
          {HINT}
        </p>
        {cut ? (
          <p className="text-sm text-warning-foreground" role="status">
            The search is limited to {MAX_SEARCH_TEXT_CHARS} characters; the rest was cut.
          </p>
        ) : null}
      </div>
      {results}
    </section>
  );
}
