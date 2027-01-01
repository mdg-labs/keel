import { createRoute, useNavigate, useRouter } from "@tanstack/react-router";
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { focusItemInView, isItemPage } from "@/features/item-detail/open-page";
import { ItemPage } from "@/features/item-detail/page";
import { itemSlots } from "@/features/item-detail/slots";
import { readLastOpen } from "@/features/shell/device-state";
import type { NodeId } from "@/lib/bindings.gen";
import { rootRoute } from "./root";

/**
 * What leaving the page does, however it is left. A field that has the focus when the window's
 * history moves is left first, so that what was typed in it is sent: a field that is only removed
 * sends nothing. Back in a view, the item that was on the page gets the focus.
 */
function useLeaving(itemId: NodeId) {
  const router = useRouter();
  const shown = useRef<{ id: NodeId; key: string | undefined }>({ id: itemId, key: undefined });

  useEffect(() => {
    const stop = router.history.subscribe(() => {
      if (router.history.location.pathname.endsWith(`/items/${shown.current.id}`)) return;
      const focused = document.activeElement;
      if (focused instanceof HTMLElement && focused.closest("[data-slot=item-page]")) focused.blur();
    });
    return () => {
      stop();
      if (!isItemPage(router.history.location.pathname)) focusItemInView(shown.current);
    };
  }, [router]);

  // The address moves on before the page does, so the item is taken from the route until the page
  // says which one it shows.
  useLayoutEffect(() => {
    if (shown.current.id !== itemId) shown.current = { id: itemId, key: undefined };
  }, [itemId]);

  return useCallback((id: NodeId, key: string) => {
    shown.current = { id, key };
  }, []);
}

function ItemPageRoute() {
  const { projectId, itemId } = itemPageRoute.useParams();
  const { item: panelItem } = itemPageRoute.useSearch();
  const navigate = useNavigate();
  const router = useRouter();
  const onShown = useLeaving(itemId);

  const openItem = (id: NodeId) =>
    void navigate({ to: "/projects/$projectId/items/$itemId", params: { projectId, itemId: id }, search: {} });

  // The view of the project that was open last, else its list. The entry of the deleted item's page
  // is replaced, and nothing moves once the person has gone elsewhere.
  function leaveForProject() {
    if (!router.history.location.pathname.endsWith(`/items/${itemId}`)) return;
    const last = readLastOpen();
    const view = last?.projectId === projectId ? last.view : "list";
    void navigate({ to: `/projects/$projectId/${view}`, params: { projectId }, search: {}, replace: true });
  }

  return (
    <ItemPage
      covered={panelItem !== undefined}
      itemId={itemId}
      onDeleted={leaveForProject}
      onShown={onShown}
      projectId={projectId}
      slots={itemSlots({
        onOpenItem: openItem,
        onOpenProject: (id) =>
          void navigate({ to: "/projects/$projectId/list", params: { projectId: id }, search: {} }),
        onOpenProjectSettings: (id) =>
          void navigate({ to: "/projects/$projectId/settings", params: { projectId: id }, search: {} }),
      })}
    />
  );
}

export const itemPageRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/projects/$projectId/items/$itemId",
  component: ItemPageRoute,
});
