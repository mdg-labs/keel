import { useNavigate, useSearch } from "@tanstack/react-router";
import { useWorkspaceOpen } from "@/lib/use-core";
import { attachmentsSlot } from "./attachments/attachments-section";
import { descriptionSlot } from "./description/description-section";
import { dependenciesSlot } from "./dependencies/dependencies-section";
import { customFieldsSlot } from "./fields/fields-section";
import { hierarchySlot } from "./hierarchy/hierarchy";
import { historySlot } from "./history-tab";
import { ItemDetailPanel } from "./panel";

/**
 * The detail panel of the route the app is on: it follows the `item` search parameter, so it
 * opens on any route and from a link, and closing it removes the parameter. Nothing renders until
 * the workspace is open; `Shell` runs the query that opens it and this only reads its state.
 */
export function ItemDetailHost() {
  const open = useWorkspaceOpen();
  const { item } = useSearch({ strict: false });
  const navigate = useNavigate();

  if (!open) return null;
  return (
    <ItemDetailPanel
      itemId={item}
      onClose={() => void navigate({ to: ".", search: (previous) => ({ ...previous, item: undefined }) })}
      slots={{
        description: descriptionSlot(),
        attachments: attachmentsSlot(),
        customFields: customFieldsSlot({
          onOpenProjectSettings: (projectId) =>
            void navigate({ to: "/projects/$projectId/settings", params: { projectId }, search: {} }),
        }),
        dependencies: dependenciesSlot({
          onOpenItem: (id) =>
            void navigate({ to: ".", search: (previous) => ({ ...previous, item: id }) }),
        }),
        history: historySlot(),
        hierarchy: hierarchySlot({
          onOpenItem: (id) =>
            void navigate({ to: ".", search: (previous) => ({ ...previous, item: id }) }),
          onOpenProject: (projectId) =>
            void navigate({ to: "/projects/$projectId/list", params: { projectId }, search: {} }),
        }),
      }}
    />
  );
}
