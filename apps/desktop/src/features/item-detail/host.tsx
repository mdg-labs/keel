import { useNavigate, useRouter, useRouterState, useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useWorkspaceOpen } from "@/lib/use-core";
import { isItemPage, openItemPage, PAGE_ASKED_AGAIN } from "./open-page";
import { ItemDetailPanel } from "./panel";
import { itemSlots } from "./slots";

/**
 * The detail panel of the route the app is on: it follows the `item` search parameter, so it
 * opens on any route and from a link, and closing it removes the parameter. Nothing renders until
 * the workspace is open; `Shell` runs the query that opens it and this only reads its state.
 */
export function ItemDetailHost() {
  const open = useWorkspaceOpen();
  const { item } = useSearch({ strict: false });
  const navigate = useNavigate();
  const router = useRouter();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  // The page the panel is open over.
  const [over, setOver] = useState(pathname);
  if (item !== undefined && over !== pathname) setOver(pathname);
  // Set once the page on show was asked for, until a panel opens again.
  const [askedAgain, setAskedAgain] = useState(false);
  const [shown, setShown] = useState(item);
  if (shown !== item) {
    setShown(item);
    if (item !== undefined) setAskedAgain(false);
  }
  useEffect(() => {
    const onAskedAgain = () => setAskedAgain(true);
    document.addEventListener(PAGE_ASKED_AGAIN, onAskedAgain);
    return () => document.removeEventListener(PAGE_ASKED_AGAIN, onAskedAgain);
  }, []);

  if (!open) return null;
  return (
    <ItemDetailPanel
      // A panel that closes because an item's page was asked for, or over a page it was not over,
      // leaves the focus to that page. Any other gives it back only when the focus is nowhere or
      // still in the panel: a boolean keeps that guard of the library's, which a function drops.
      finalFocus={!(askedAgain || (isItemPage(pathname) && pathname !== over))}
      itemId={item}
      onClose={() => void navigate({ to: ".", search: (previous) => ({ ...previous, item: undefined }) })}
      onOpenPage={(detail) =>
        void openItemPage(router, { projectId: detail.project, itemId: detail.node.id })
      }
      slots={itemSlots({
        onOpenItem: (id) =>
          void navigate({ to: ".", search: (previous) => ({ ...previous, item: id }) }),
        onOpenProject: (projectId) =>
          void navigate({ to: "/projects/$projectId/list", params: { projectId }, search: {} }),
        onOpenProjectSettings: (projectId) =>
          void navigate({ to: "/projects/$projectId/settings", params: { projectId }, search: {} }),
      })}
    />
  );
}
