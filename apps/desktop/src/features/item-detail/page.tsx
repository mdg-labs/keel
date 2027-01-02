// The page of an item (docs/design.md section 6.13): the content of the detail panel in a reading
// column, and the properties in a rail beside it.
import { SearchXIcon } from "lucide-react";
import { type ReactNode, type RefObject, useCallback, useEffect, useId, useRef } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import { MarkerBadges } from "@/features/markers/marker-badge";
import { HeaderActions, PageHeader, PageTrail } from "@/features/shell/header-bar";
import { ReadingPage } from "@/features/shell/reading-page";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, Node_Serialize, NodeId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";
import { cn } from "@/lib/utils";
import { FieldAnchors } from "./fields/fields-section";
import { ItemHeader } from "./header";
import {
  dropTargetOf,
  ItemAlerts,
  type ItemBodyState,
  type ItemDetailSlots,
  ItemHeading,
  ItemSections,
  ItemSlot,
  pathActionsOf,
  useItemBody,
} from "./item-content";
import { CLOSING_OVER_PAGE, KEPT_FOCUS, OPEN_OVER_PAGE, OVER_PAGE, PAGE_ASKED_AGAIN } from "./open-page";
import { ItemPropertyRows, ItemStamps } from "./properties";
import { PropertyRowSkeleton } from "./property-row";
import { EditedItemKey } from "./use-item-edits";

/** The text every node ID of the core is written as. */
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

// One column until the window is 1280 px wide, with the rail's rows under the title; from there the
// rail is at the right of a column of 720 px of text.
const GRID =
  "grid min-h-full grid-cols-1 content-start xl:grid-cols-[minmax(0,1fr)_16rem] xl:grid-rows-[auto_1fr]";
const COLUMN = "mx-auto flex w-full min-w-0 max-w-196 flex-col px-8";
const HEAD = cn(COLUMN, "gap-2 pt-8 pb-3 xl:col-start-1 xl:row-start-1");
const RAIL = cn(
  COLUMN,
  "gap-1 pb-4 xl:col-start-2 xl:row-span-2 xl:row-start-1 xl:border-s xl:px-3 xl:pt-8",
);
const CONTENT = cn(COLUMN, "gap-3 pb-8 xl:col-start-1 xl:row-start-2");

/** What the page shows while it loads: the shape of the title, of the rows and of the description. */
function LoadingPage() {
  return (
    <Delayed>
      <div aria-label="Loading item" className={cn(GRID, "min-h-0 flex-1")} role="status">
        <div className={HEAD}>
          <Skeleton className="h-7 w-2/3" />
        </div>
        <div className={RAIL}>
          {[0, 1, 2, 3, 4].map((row) => (
            <PropertyRowSkeleton key={row} />
          ))}
        </div>
        <div className={CONTENT}>
          <Skeleton className="h-3 w-20" />
          <Skeleton className="h-28 w-full" />
        </div>
      </div>
    </Delayed>
  );
}

/**
 * A state that is not an open item. The header bar still names the project, which is the way back
 * from a page that was opened by its address.
 */
function StatePage({ project, children }: { project: Node_Serialize | undefined; children: ReactNode }) {
  return (
    <>
      <PageHeader
        name="Item"
        parent={
          project
            ? { name: project.title, to: "/projects/$projectId/list", params: { projectId: project.id } }
            : undefined
        }
      />
      {children}
    </>
  );
}

/** How many frames what had the focus is given to hand it on, before the page takes it. */
const HAND_ON_FRAMES = 3;

/** The dialogs that take the whole window. */
const MODAL = "[data-slot=dialog-popup],[data-slot=alert-dialog-popup],[data-slot=command-dialog-popup]";

/** Focuses `to`; what has left the document, is hidden or is disabled gives way to `otherwise`. */
function focusOr(to: Element | null, otherwise: HTMLElement | null): void {
  if (to instanceof HTMLElement) to.focus({ preventScroll: true });
  if (!to || document.activeElement !== to) otherwise?.focus({ preventScroll: true });
}

/**
 * Keeps the focus from being nowhere on the page: where what closes over the page, or what is
 * removed from it, leaves it there, it goes to the page's scrolling area, and a key pressed
 * meanwhile is heard from there. It is never moved from what the person has gone to. A dialog may
 * not know what opened it, and what the library falls back to can be a field the person is not in:
 * where one is removed with the focus in it, the page puts the focus back on what had it before.
 */
function useKeptFocus(region: RefObject<HTMLElement | null>, covered: boolean): void {
  const frame = useRef(0);
  // What the focus left for what is over the page, until it is on the page again.
  const opener = useRef<Element | null>(null);
  const reclaim = useCallback(() => {
    cancelAnimationFrame(frame.current);
    let frames = 0;
    const attempt = () => {
      // What is open over the page holds the focus, and closing it comes back here.
      if (document.querySelector(OPEN_OVER_PAGE)) return;
      frames += 1;
      if (frames <= HAND_ON_FRAMES || document.querySelector(CLOSING_OVER_PAGE)) {
        frame.current = requestAnimationFrame(attempt);
        return;
      }
      const active = document.activeElement;
      if (!active || active === document.body) {
        region.current?.focus({ preventScroll: true });
        region.current?.setAttribute(KEPT_FOCUS, "");
      }
    };
    frame.current = requestAnimationFrame(attempt);
  }, [region]);

  useEffect(() => {
    const onFocusIn = ({ target }: FocusEvent) => {
      if (target instanceof Element && !target.closest(OVER_PAGE)) opener.current = null;
    };
    const onFocusOut = ({ target, relatedTarget }: FocusEvent) => {
      if (!(target instanceof Element)) return;
      if (relatedTarget instanceof Element) {
        if (!target.closest(OVER_PAGE) && relatedTarget.closest(OVER_PAGE)) opener.current = target;
      } else if (target.closest(MODAL)) {
        const from = opener.current;
        // The library returns the focus in a microtask of its own, which the removal may queue
        // after this one: the second of these runs after it, and before anything the person does.
        queueMicrotask(() =>
          queueMicrotask(() => {
            if (target.isConnected || document.querySelector(OPEN_OVER_PAGE)) return;
            focusOr(from, region.current);
          }),
        );
      }
      if (target !== region.current) reclaim();
      else target.removeAttribute(KEPT_FOCUS);
    };
    // The page was asked for again: it is the page that takes the focus, not what opened anything.
    const onAskedAgain = () => {
      opener.current = null;
      reclaim();
    };
    // Before every other listener, so that what the key opens returns the focus here. Tab goes on
    // from where the focus was.
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.target !== document.body || event.key === "Tab") return;
      if (!document.querySelector(OPEN_OVER_PAGE)) region.current?.focus({ preventScroll: true });
    };
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("focusout", onFocusOut);
    document.addEventListener(PAGE_ASKED_AGAIN, onAskedAgain);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("focusin", onFocusIn);
      document.removeEventListener("focusout", onFocusOut);
      document.removeEventListener(PAGE_ASKED_AGAIN, onAskedAgain);
      window.removeEventListener("keydown", onKeyDown, true);
      cancelAnimationFrame(frame.current);
    };
  }, [region, reclaim]);

  // A panel that closes over the page need not have had the focus when it went.
  const wasCovered = useRef(covered);
  useEffect(() => {
    if (wasCovered.current && !covered) reclaim();
    wasCovered.current = covered;
  }, [covered, reclaim]);
}

type PageProps = {
  slots: ItemDetailSlots;
  /** A panel is open over the page. */
  covered: boolean;
  /** Runs once the page's "Delete…" has deleted the item. */
  onDeleted: () => void;
  /** Tells which item the page is showing. */
  onShown: (id: NodeId, key: string) => void;
};

function PageContent({
  detail,
  refresh,
  body,
  slots,
  covered,
  onDeleted,
  onShown,
}: {
  detail: ItemDetail_Serialize;
  refresh: { error: CoreError; retry: () => void } | null;
  body: ItemBodyState;
} & PageProps) {
  const { node } = detail;
  const { lookups, markers } = body;
  const heading = useId();
  const region = useRef<HTMLDivElement>(null);
  const coveredAtFirst = useRef(covered);

  useEffect(() => onShown(node.id, node.key), [onShown, node.id, node.key]);
  useKeptFocus(region, covered);

  // Whatever led here went away with the focus on it, or closed over it: the page takes the focus,
  // and Tab and the scrolling keys start from it. Focus that is somewhere else stays there.
  useEffect(() => {
    if (coveredAtFirst.current) return;
    // Two frames on: a panel that is closing takes the focus of a removed control for itself first.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        const active = document.activeElement;
        if (!active || active === document.body || active.closest("[data-closed], [data-ending-style]")) {
          region.current?.focus({ preventScroll: true });
        }
      });
    });
    return () => cancelAnimationFrame(frame);
  }, []);

  return (
    <div className="relative flex min-h-0 flex-1 flex-col" data-slot="item-page">
      {dropTargetOf(slots, detail)}
      <ItemHeader
        badges={<MarkerBadges markers={markers} />}
        detail={detail}
        frame={({ trail, menu }) => (
          <>
            <PageTrail>{trail}</PageTrail>
            <HeaderActions>{menu}</HeaderActions>
          </>
        )}
        onDeleted={onDeleted}
        pathActions={pathActionsOf(slots)}
      />
      <div
        aria-labelledby={heading}
        className="min-h-0 flex-1 overflow-y-auto outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
        data-slot="item-page-region"
        ref={region}
        role="region"
        // Tabbable: what closes over the page returns the focus to this area itself only then, and
        // to the first field in it otherwise.
        tabIndex={0}
      >
        <h1 className="sr-only" id={heading}>
          {node.key} {node.title}
        </h1>
        <div className={GRID}>
          <div className={HEAD} data-slot="item-page-head">
            <ItemHeading body={body} detail={detail} refresh={refresh} />
          </div>
          <div aria-label="Properties" className={RAIL} data-slot="item-page-rail" role="group">
            <ItemPropertyRows
              detail={detail}
              errors={body.errors}
              onEdit={body.onEdit}
              people={lookups.people}
              statuses={lookups.statuses}
              workflow={lookups.workflow}
            />
            <FieldAnchors.Provider value={!covered}>
              <ItemSlot detail={detail} slot="customFields" slots={slots} />
            </FieldAnchors.Provider>
            <ItemStamps detail={detail} people={lookups.people} />
          </div>
          <div className={CONTENT} data-slot="item-page-content">
            <ItemAlerts
              detail={detail}
              markers={markers}
              markersRead={body.markersRead}
              setTab={body.setTab}
            />
            <ItemSections detail={detail} setTab={body.setTab} slots={slots} tab={body.tab} />
          </div>
        </div>
      </div>
    </div>
  );
}

function LoadedPage({
  project,
  ...props
}: {
  project: Node_Serialize | undefined;
  detail: ItemDetail_Serialize;
  refresh: { error: CoreError; retry: () => void } | null;
} & PageProps) {
  const body = useItemBody(props.detail);
  const { lookups } = body;

  if (lookups.error && !lookups.loaded) {
    return (
      <StatePage project={project}>
        <ReadingPage>
          <ErrorState
            error={lookups.error}
            onRetry={lookups.refetch}
            size="view"
            title="The item's properties could not be loaded"
          />
        </ReadingPage>
      </StatePage>
    );
  }
  if (lookups.isPending) {
    return (
      <StatePage project={project}>
        <LoadingPage />
      </StatePage>
    );
  }
  return <PageContent body={body} {...props} />;
}

/** The page of the item `itemId` of the project `projectId`, with the states of the panel. */
export function ItemPage({
  projectId,
  itemId,
  ...props
}: { projectId: NodeId; itemId: NodeId } & PageProps) {
  const item = useCoreQuery({ type: "get_item", id: itemId, include_deleted: false }, "item");
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const project = projects.data?.find((candidate) => candidate.id === projectId);

  // An address that holds no ID is refused before the core looks for it: it names no item.
  const noSuchId = item.error?.kind === "framework" && !UUID.test(itemId);

  if (item.isPending) {
    return (
      <StatePage project={project}>
        <LoadingPage />
      </StatePage>
    );
  }
  if (item.isError && item.data === undefined && !noSuchId) {
    return (
      <StatePage project={project}>
        <ReadingPage>
          <ErrorState
            error={item.error}
            onRetry={() => void item.refetch()}
            size="view"
            title="The item could not be loaded"
          />
        </ReadingPage>
      </StatePage>
    );
  }
  const detail = item.data;
  if (!detail || detail.project !== projectId || detail.node.kind === "project") {
    return (
      <StatePage project={project}>
        <ReadingPage>
          <EmptyState
            description="This project has no such item, or it was deleted."
            icon={SearchXIcon}
            title="Item not found"
          />
        </ReadingPage>
      </StatePage>
    );
  }
  return (
    <EditedItemKey.Provider value={detail.node.key}>
      <LoadedPage
        detail={detail}
        key={detail.node.id}
        project={project}
        refresh={item.isError ? { error: item.error, retry: () => void item.refetch() } : null}
        {...props}
      />
    </EditedItemKey.Provider>
  );
}
