import {
  createContext,
  type ReactNode,
  useContext,
  useLayoutEffect,
  useMemo,
  useState,
} from "react";
import { Link, type LinkProps } from "@tanstack/react-router";
import { createPortal } from "react-dom";
import { ShortcutHint } from "@/components/marks";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { SidebarTrigger } from "@/components/ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/** The page a page belongs to, as a breadcrumb link: `params` fill the parameters of `to`. */
type Parent = { name: string; to: LinkProps["to"]; params?: Record<string, string> };

/**
 * Where a route says what the header bar shows (docs/design.md section 6.1): the page's name, the
 * last part of the breadcrumb, and an element its page-level actions are drawn into.
 */
type NamedPage = {
  name: string;
  /** The page this one belongs to, drawn as a link between the workspace and the name. */
  parent?: Parent;
  /** Whether the name is the page's heading; false for a page that still draws its own. */
  heading: boolean;
  /** Drawn in place of the name inside the heading, for a name that is also a control. */
  control?: ReactNode;
};

/** A named page, or one that draws the rest of the breadcrumb itself with `PageTrail`. */
type Page = NamedPage | { trail: true };

type HeaderBarContextValue = {
  setPage: (page: Page | null) => void;
  actionsSlot: HTMLElement | null;
  trailSlot: HTMLElement | null;
};

const HeaderBarContext = createContext<HeaderBarContextValue>({
  setPage: () => {},
  actionsSlot: null,
  trailSlot: null,
});

const BAR = "flex h-11 shrink-0 items-center gap-2 border-b px-3";
const PAGE_NAME = "truncate font-semibold text-foreground text-title";

function SidebarToggle() {
  return (
    <Tooltip>
      <TooltipTrigger render={<SidebarTrigger />} />
      <TooltipPopup side="bottom">
        <span className="flex items-center gap-2">
          Toggle sidebar
          <span className="flex items-center gap-1">
            <ShortcutHint>Ctrl</ShortcutHint>
            <ShortcutHint>B</ShortcutHint>
          </span>
        </span>
      </TooltipPopup>
    </Tooltip>
  );
}

/**
 * The bar every route renders: the sidebar toggle, the breadcrumb (workspace, then the page a
 * route names with `PageHeader` or draws with `PageTrail`) and the slot for the actions a route
 * draws with `HeaderActions`.
 */
function HeaderBar({
  workspaceName,
  page,
  onActionsSlot,
  onTrailSlot,
}: {
  workspaceName: string;
  page: Page | null;
  onActionsSlot: (element: HTMLElement | null) => void;
  onTrailSlot: (element: HTMLElement | null) => void;
}) {
  return (
    <header className={BAR} data-slot="header-bar">
      <SidebarToggle />
      <Breadcrumb className="min-w-0 flex-1">
        <BreadcrumbList className="flex-nowrap gap-1.5 text-ui sm:gap-1.5">
          <BreadcrumbItem className="min-w-0">
            <span className="truncate" title={workspaceName}>
              {workspaceName}
            </span>
          </BreadcrumbItem>
          {page && "trail" in page ? (
            <>
              <BreadcrumbSeparator />
              <BreadcrumbItem className="min-w-0 flex-1 gap-2" ref={onTrailSlot} />
            </>
          ) : page ? (
            <>
              {page.parent ? (
                <>
                  <BreadcrumbSeparator />
                  <BreadcrumbItem className="min-w-0">
                    <BreadcrumbLink
                      className="truncate"
                      render={<Link params={page.parent.params as LinkProps["params"]} to={page.parent.to} />}
                    >
                      {page.parent.name}
                    </BreadcrumbLink>
                  </BreadcrumbItem>
                </>
              ) : null}
              <BreadcrumbSeparator />
              <BreadcrumbItem className="min-w-0">
                {page.heading ? (
                  <h1
                    aria-current="page"
                    // A control's button has 8 px of padding that the heading's own edge must not clip.
                    className={cn(PAGE_NAME, page.control ? "-ms-2" : undefined)}
                  >
                    {page.control ?? page.name}
                  </h1>
                ) : (
                  <BreadcrumbPage className={PAGE_NAME}>{page.name}</BreadcrumbPage>
                )}
              </BreadcrumbItem>
            </>
          ) : null}
        </BreadcrumbList>
      </Breadcrumb>
      <div className="flex shrink-0 items-center gap-2" data-slot="header-actions" ref={onActionsSlot} />
    </header>
  );
}

/** Holds what the routes tell the header bar, and draws the bar above `children`. */
export function HeaderBarFrame({
  workspaceName,
  children,
}: {
  workspaceName: string;
  children: ReactNode;
}) {
  const [page, setPage] = useState<Page | null>(null);
  const [actionsSlot, setActionsSlot] = useState<HTMLElement | null>(null);
  const [trailSlot, setTrailSlot] = useState<HTMLElement | null>(null);
  const value = useMemo(() => ({ setPage, actionsSlot, trailSlot }), [actionsSlot, trailSlot]);
  return (
    <HeaderBarContext.Provider value={value}>
      <HeaderBar
        onActionsSlot={setActionsSlot}
        onTrailSlot={setTrailSlot}
        page={page}
        workspaceName={workspaceName}
      />
      {children}
    </HeaderBarContext.Provider>
  );
}

/**
 * Names the page in the header bar for as long as the route renders it. The name is the page's
 * heading unless `heading` is false, for a page that still draws its own. A `control` (a menu
 * that switches to another page, say) is drawn inside the heading in place of the plain name; keep
 * its identity stable between renders, or the bar is told again each time. A `parent` puts a
 * link to the page this one belongs to between the workspace and the name; a `parent` route with
 * parameters names them in `params`.
 */
export function PageHeader({
  name,
  heading = true,
  control,
  parent,
}: {
  name: string;
  heading?: boolean;
  control?: ReactNode;
  parent?: Parent;
}) {
  const { setPage } = useContext(HeaderBarContext);
  const parentName = parent?.name;
  const parentTo = parent?.to;
  // The params are compared by value, so a caller can pass a new object on every render.
  const parentParams = JSON.stringify(parent?.params ?? null);
  useLayoutEffect(() => {
    setPage({
      name,
      heading,
      control,
      parent:
        parentName !== undefined && parentTo !== undefined
          ? {
              name: parentName,
              to: parentTo,
              params: (JSON.parse(parentParams) as Record<string, string> | null) ?? undefined,
            }
          : undefined,
    });
    return () => setPage(null);
  }, [setPage, name, heading, control, parentName, parentTo, parentParams]);
  return null;
}

/**
 * Draws `children` as the breadcrumb after the workspace, for a page whose path is not a name and
 * at most one page above it, for as long as the route renders it. The page draws its own heading.
 */
export function PageTrail({ children }: { children: ReactNode }) {
  const { setPage, trailSlot } = useContext(HeaderBarContext);
  useLayoutEffect(() => {
    setPage({ trail: true });
    return () => setPage(null);
  }, [setPage]);
  return trailSlot ? createPortal(children, trailSlot) : null;
}

/** Draws `children` on the right of the header bar, for as long as the route renders it. */
export function HeaderActions({ children }: { children: ReactNode }) {
  const { actionsSlot } = useContext(HeaderBarContext);
  return actionsSlot ? createPortal(children, actionsSlot) : null;
}
