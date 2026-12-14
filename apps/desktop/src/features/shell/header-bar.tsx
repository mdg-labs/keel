import {
  createContext,
  type ReactNode,
  useContext,
  useLayoutEffect,
  useMemo,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { ShortcutHint } from "@/components/marks";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { SidebarTrigger } from "@/components/ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";

/**
 * Where a route says what the header bar shows (docs/design.md section 6.1): the page's name, the
 * last part of the breadcrumb, and an element its page-level actions are drawn into.
 */
type Page = {
  name: string;
  /** Whether the name is the page's heading; false for a page that still draws its own. */
  heading: boolean;
  /** Drawn in place of the name inside the heading, for a name that is also a control. */
  control?: ReactNode;
};

type HeaderBarContextValue = {
  setPage: (page: Page | null) => void;
  actionsSlot: HTMLElement | null;
};

const HeaderBarContext = createContext<HeaderBarContextValue>({
  setPage: () => {},
  actionsSlot: null,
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
 * route names with `PageHeader`) and the slot for the actions a route draws with `HeaderActions`.
 */
function HeaderBar({
  workspaceName,
  page,
  onActionsSlot,
}: {
  workspaceName: string;
  page: Page | null;
  onActionsSlot: (element: HTMLElement | null) => void;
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
          {page ? (
            <>
              <BreadcrumbSeparator />
              <BreadcrumbItem className="min-w-0">
                {page.heading ? (
                  <h1 aria-current="page" className={PAGE_NAME}>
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
  const value = useMemo(() => ({ setPage, actionsSlot }), [actionsSlot]);
  return (
    <HeaderBarContext.Provider value={value}>
      <HeaderBar onActionsSlot={setActionsSlot} page={page} workspaceName={workspaceName} />
      {children}
    </HeaderBarContext.Provider>
  );
}

/**
 * Names the page in the header bar for as long as the route renders it. The name is the page's
 * heading unless `heading` is false, for a page that still draws its own. A `control` (a menu
 * that switches to another page, say) is drawn inside the heading in place of the plain name; keep
 * its identity stable between renders, or the bar is told again each time.
 */
export function PageHeader({
  name,
  heading = true,
  control,
}: {
  name: string;
  heading?: boolean;
  control?: ReactNode;
}) {
  const { setPage } = useContext(HeaderBarContext);
  useLayoutEffect(() => {
    setPage({ name, heading, control });
    return () => setPage(null);
  }, [setPage, name, heading, control]);
  return null;
}

/** Draws `children` on the right of the header bar, for as long as the route renders it. */
export function HeaderActions({ children }: { children: ReactNode }) {
  const { actionsSlot } = useContext(HeaderBarContext);
  return actionsSlot ? createPortal(children, actionsSlot) : null;
}
