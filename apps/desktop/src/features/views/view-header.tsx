import { BookmarkIcon, RotateCcwIcon, Undo2Icon, XIcon } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { localToday } from "@/features/filters/ast";
import type { ProjectView } from "@/features/shell/device-state";
import { forgetLastView, storeLastView } from "@/features/shell/device-state";
import type { Node_Serialize, SavedView_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { useViewCommand } from "./use-views";
import {
  hasState,
  isModified,
  searchOfState,
  stateOfSearch,
  stateOfView,
  type ViewSearch,
  viewUpdate,
} from "./view-state";

/** The row under the toolbar that says which saved view is open: one line, with a hairline below, like the filter row. */
function Strip({ children, label = "Saved view" }: { children: ReactNode; label?: string }) {
  return (
    <div
      aria-label={label}
      className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-1 text-ui"
      role="group"
    >
      {children}
    </div>
  );
}

const SMALL_BUTTON = "text-ui sm:text-ui";

/** Whether a view can be shown on the page that is open: a view of this kind, of this project or of the workspace. */
function fits(view: SavedView_Serialize, kind: ProjectView, projectId: string): boolean {
  return (
    view.kind === kind && (view.scope.type === "workspace" || view.scope.project === projectId)
  );
}

function CloseView({ onClose }: { onClose: () => void }) {
  return (
    <Button className={SMALL_BUTTON} onClick={onClose} size="sm" variant="ghost">
      <XIcon />
      Close view
    </Button>
  );
}

/** The view is deleted: it says so, and offers to bring it back unless the workspace is read-only; the list shows what the URL says. */
function DeletedView({ view, onClose }: { view: SavedView_Serialize; onClose: () => void }) {
  const command = useViewCommand();
  const readOnly = useReadOnly();
  const [failure, setFailure] = useState<string | null>(null);

  async function restore() {
    setFailure(null);
    try {
      await command.run({ type: "restore_view", id: view.id });
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
    }
  }

  return (
    <Strip>
      <BookmarkIcon aria-hidden className="size-3.5 text-muted-foreground" />
      <span className="font-medium">{view.name}</span>
      <span className="text-muted-foreground">This view was deleted.</span>
      <Button
        className={SMALL_BUTTON}
        disabled={readOnly || command.isPending}
        onClick={() => void restore()}
        size="sm"
        variant="outline"
      >
        <Undo2Icon />
        Restore view
      </Button>
      <CloseView onClose={onClose} />
      {failure ? (
        <p className="basis-full text-destructive-foreground text-xs" role="alert">
          {failure}
        </p>
      ) : null}
    </Strip>
  );
}

/**
 * The view is live and fits this page. It starts the state of the page from the view when the
 * URL carries none (a link to the view, not one that came from the sidebar), says when the state
 * on screen differs from the view's ("Modified"), and offers "Update view", which stores the
 * state on screen in the view, and "Reset", which puts the view's state back on screen. A board
 * view keeps only the filter (`view-state.ts`): the list's sort and grouping in the URL neither
 * start it, mark it modified nor reach the view, and Reset leaves them.
 */
function LiveView({
  view,
  projectId,
  search,
  onSearch,
}: {
  view: SavedView_Serialize;
  projectId: string;
  search: ViewSearch;
  onSearch: (patch: Partial<ViewSearch>) => void;
}) {
  const command = useViewCommand();
  const readOnly = useReadOnly();
  const [failure, setFailure] = useState<string | null>(null);
  const saved = stateOfView(view);
  const modified = isModified(search, view);
  const started = useRef(false);

  useEffect(() => {
    storeLastView(projectId, view.id);
  }, [projectId, view.id]);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    if (hasState(search, view.kind)) return;
    const wanted = searchOfState(saved.state, view.kind);
    if (hasState(wanted, view.kind)) onSearch(wanted);
  });

  async function update() {
    setFailure(null);
    const parts = viewUpdate(stateOfSearch(search, view.kind), view.kind, localToday());
    try {
      await command.run({ type: "update_view", id: view.id, ...parts, columns: { type: "keep" } });
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
    }
  }

  const note =
    saved.unsupported.filter > 0 || saved.unsupported.group
      ? "Some of this view's conditions cannot be shown here and are not applied."
      : null;
  return (
    <Strip>
      <BookmarkIcon aria-hidden className="size-3.5 text-muted-foreground" />
      <span className="font-medium">{view.name}</span>
      {modified ? <Badge variant="warning">Modified</Badge> : null}
      {modified ? (
        <>
          <Button
            className={SMALL_BUTTON}
            disabled={readOnly || command.isPending}
            onClick={() => void update()}
            size="sm"
            variant="outline"
          >
            Update view
          </Button>
          <Button
            className={SMALL_BUTTON}
            onClick={() => onSearch(searchOfState(saved.state, view.kind))}
            size="sm"
            variant="ghost"
          >
            <RotateCcwIcon />
            Reset
          </Button>
        </>
      ) : null}
      {note ? <span className="text-muted-foreground">{note}</span> : null}
      {failure ? (
        <p className="basis-full text-destructive-foreground text-xs" role="alert">
          {failure}
        </p>
      ) : null}
    </Strip>
  );
}

/**
 * The saved view named by the `view` parameter of the URL, as the row under the toolbar. It
 * reads the view; while that is loading or failed it says so, and a view that does not exist, is
 * deleted or does not fit this page (another kind or project) is said so too, with a way to leave
 * it. The state of the page stays whatever the URL carries.
 */
export function OpenView({
  viewId,
  kind,
  project,
  search,
  onSearch,
}: {
  viewId: string;
  kind: ProjectView;
  project: Node_Serialize;
  search: ViewSearch;
  onSearch: (patch: Partial<ViewSearch>) => void;
}) {
  const view = useCoreQuery({ type: "get_view", id: viewId }, "view");
  const leave = () => onSearch({ view: undefined });
  const gone = view.isSuccess && (view.data === null || view.data.tombstone !== null);
  useEffect(() => {
    if (gone) forgetLastView(project.id, viewId);
  }, [gone, project.id, viewId]);

  const found = view.data;
  if (found === undefined && !view.isError) {
    return (
      <Strip>
        <span className="text-muted-foreground" role="status">
          Loading view
        </span>
      </Strip>
    );
  }
  if (found === undefined) {
    return (
      <Strip>
        <span className="text-destructive-foreground" role="alert">
          The view could not be loaded: {view.error.message}
        </span>
        <Button className={SMALL_BUTTON} onClick={() => void view.refetch()} size="sm" variant="outline">
          Try again
        </Button>
        <CloseView onClose={leave} />
      </Strip>
    );
  }
  if (found === null) {
    return (
      <Strip>
        <span className="text-muted-foreground">This view does not exist.</span>
        <CloseView onClose={leave} />
      </Strip>
    );
  }
  if (found.tombstone !== null) {
    return <DeletedView onClose={leave} view={found} />;
  }
  if (!fits(found, kind, project.id)) {
    return (
      <Strip>
        <span className="font-medium">{found.name}</span>
        <span className="text-muted-foreground">This view cannot be shown here.</span>
        <CloseView onClose={leave} />
      </Strip>
    );
  }
  return <LiveView onSearch={onSearch} projectId={project.id} search={search} view={found} />;
}
