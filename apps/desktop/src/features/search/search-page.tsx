import { SearchIcon, SearchXIcon } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Count } from "@/components/marks";
import { Input } from "@/components/ui/input";
import { useItemLookups } from "@/features/items/lookups";
import { EmptyState, ErrorState } from "@/features/shell/states";
import { Toolbar } from "@/features/shell/toolbar";
import { useCoreQuery } from "@/lib/use-core";
import { ProjectScope } from "./project-scope";
import { LoadingResults, SearchResults } from "./search-results";
import { clipSearchText, MAX_SEARCH_TEXT_CHARS } from "./search-params";
import { useSearchPages } from "./use-search";

/** How long the text rests before it is searched for. */
export const SEARCH_DEBOUNCE_MS = 300;

const HINT = "Every word must match, and words match by prefix: “sto” finds “storage”.";

/**
 * The search page: a toolbar with a text box, an optional project and the count of matches, and
 * below it the matches as rows in the order the core ranks them, filling the pane. The text and
 * the project are the caller's (the route keeps them in the URL); `onQueryChange` is called once
 * the typing has rested, with the text as typed. `openItem` is the item whose panel is open.
 */
export function SearchPage({
  text,
  projectId,
  onQueryChange,
  onProjectChange,
  openItem,
  onOpenItem,
  pageSize,
}: {
  text: string;
  projectId: string | undefined;
  onQueryChange: (text: string) => void;
  onProjectChange: (projectId: string | undefined) => void;
  openItem?: string;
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

  let results: ReactNode;
  let count: ReactNode = null;
  if (!searching) {
    results = (
      <EmptyState
        description={<span id="search-hint">{HINT}</span>}
        icon={SearchIcon}
        title="Search the workspace"
      />
    );
  } else if (projects.isError) {
    results = (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        size="view"
        title="The projects could not be loaded"
      />
    );
  } else if (lookups.error) {
    results = (
      <ErrorState
        error={lookups.error}
        onRetry={lookups.refetch}
        size="view"
        title="The statuses could not be loaded"
      />
    );
  } else if (
    search.isError &&
    (search.data === undefined || (search.rows.length === 0 && search.total === 0))
  ) {
    results = (
      <ErrorState
        error={search.error}
        onRetry={() => void search.refetch()}
        size="view"
        title="The search failed"
      />
    );
  } else if (search.data === undefined || lookups.isPending) {
    results = <LoadingResults />;
  } else if (search.rows.length === 0 && search.total === 0) {
    results = (
      <EmptyState
        description="No item has a word that begins with each of your words."
        icon={SearchXIcon}
        title="Nothing found"
      />
    );
  } else {
    count = (
      <Count aria-live="polite" className="whitespace-nowrap">
        {search.rows.length.toLocaleString()} of {search.total.toLocaleString()}
      </Count>
    );
    results = (
      <SearchResults
        onOpenItem={onOpenItem}
        openItem={openItem}
        projectNames={projectNames}
        search={search}
        showProject={scope === undefined}
        statuses={lookups.statuses}
        text={text}
      />
    );
  }

  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <Toolbar
        aria-label="Search"
        end={count}
        start={
          <>
            <div className="relative w-72">
              <SearchIcon
                aria-hidden
                className="pointer-events-none absolute start-2.5 top-1/2 z-10 size-3.5 -translate-y-1/2 text-muted-foreground"
              />
              <Input
                aria-describedby={searching ? undefined : "search-hint"}
                aria-label="Search items"
                autoFocus
                className="[&_input]:ps-7"
                onChange={(event) => {
                  const next = clipSearchText(event.target.value);
                  setCut(next !== event.target.value);
                  setDraft(next);
                }}
                placeholder="Search items"
                size="sm"
                type="search"
                value={draft}
              />
            </div>
            <ProjectScope
              onChange={onProjectChange}
              projects={projects.data ?? []}
              value={scope}
            />
          </>
        }
      />
      {cut ? (
        <p
          className="border-b px-3 py-1.5 text-ui text-warning-foreground"
          role="status"
        >
          The search is limited to {MAX_SEARCH_TEXT_CHARS} characters; the rest was cut.
        </p>
      ) : null}
      {results}
    </section>
  );
}
