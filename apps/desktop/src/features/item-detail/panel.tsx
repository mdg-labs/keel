import { SearchXIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Drawer, DrawerPanel, DrawerPopup, DrawerTitle } from "@/components/ui/drawer";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { ItemMarkerAlerts } from "@/features/markers/item-marker-alert";
import { ItemMarkersHint, MarkerBadges } from "@/features/markers/marker-badge";
import { useItemMarkers } from "@/features/markers/use-item-markers";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";
import { ItemHeaderBar, ItemTitle, PanelBar, type PathActions } from "./header";
import { ItemProperties } from "./properties";
import { PropertyRowSkeleton } from "./property-row";
import { useDetailLookups } from "./use-detail-lookups";
import { useItemEdits } from "./use-item-edits";

/** The sections later items fill, in the order the panel shows them. */
export const ITEM_DETAIL_SLOTS = ["hierarchy", "dependencies", "customFields", "description", "attachments", "history"] as const;
export type ItemDetailSlot = (typeof ITEM_DETAIL_SLOTS)[number];
type SlotFunction = (detail: ItemDetail_Serialize) => ReactNode;
/**
 * A section is its content, or a function of the item when the content depends on it. The
 * hierarchy's function may also say how the path in the header bar opens the nodes it names
 * (`pathActions`); without it the path is plain text. The attachments' function may also give what
 * takes the files dropped on the panel (`dropTarget`), which is drawn in the panel itself, so
 * that it is there on every tab.
 */
export type ItemDetailSlots = Partial<
  Record<Exclude<ItemDetailSlot, "hierarchy" | "attachments">, ReactNode | SlotFunction>
> & {
  hierarchy?: ReactNode | (SlotFunction & { pathActions?: PathActions });
  attachments?: ReactNode | (SlotFunction & { dropTarget?: SlotFunction });
};

/** The tabs of the panel are compact controls: 28 px high, in UI size (docs/design.md sections 3 and 4). */
const TAB = "h-7 text-ui sm:h-7 sm:text-ui";

/** What the panel shows while it loads: the shape of the title and of the property rows. */
function LoadingDetail() {
  return (
    <Delayed>
      <div aria-label="Loading item" className="flex flex-col gap-4" role="status">
        <Skeleton className="h-7 w-2/3" />
        <div className="flex flex-col gap-1">
          {[0, 1, 2, 3, 4].map((row) => (
            <PropertyRowSkeleton key={row} />
          ))}
        </div>
      </div>
    </Delayed>
  );
}

/** The panel's frame around a state that is not an open item: the bar with close, and the state. */
function StateFrame({ children }: { children: ReactNode }) {
  return (
    <>
      <PanelBar />
      <DrawerPanel className="min-h-0 flex-1 touch-auto p-4">{children}</DrawerPanel>
    </>
  );
}

function ItemBody({
  detail,
  refresh,
  slots,
  onClose,
}: {
  detail: ItemDetail_Serialize;
  /** The last read of the item failed while the item on show is an earlier answer. */
  refresh: { error: CoreError; retry: () => void } | null;
  slots: ItemDetailSlots;
  onClose: () => void;
}) {
  const lookups = useDetailLookups(detail.project);
  const { run, errors } = useItemEdits();
  const { node } = detail;
  const read = useItemMarkers([[node.id]]);
  const markers = read.byItem.get(node.id);

  // A failed refresh of what was loaded is shown beside the editors, which stay mounted with what
  // is typed in them; the full error replaces the panel only while there is nothing to show.
  if (lookups.error && !lookups.loaded) {
    return (
      <StateFrame>
        <ErrorState
          error={lookups.error}
          onRetry={lookups.refetch}
          title="The item's properties could not be loaded"
        />
      </StateFrame>
    );
  }
  if (lookups.isPending) {
    return (
      <StateFrame>
        <LoadingDetail />
      </StateFrame>
    );
  }

  const hierarchySlot = slots.hierarchy;
  const pathActions = typeof hierarchySlot === "function" ? hierarchySlot.pathActions : undefined;
  const attachmentsSlot = slots.attachments;
  const dropTarget = typeof attachmentsSlot === "function" ? attachmentsSlot.dropTarget : undefined;
  const section = (slot: ItemDetailSlot) => {
    const given = slots[slot];
    const content = typeof given === "function" ? given(detail) : given;
    return content ? (
      <section data-slot={`item-detail-${slot}`} key={slot}>
        {content}
      </section>
    ) : null;
  };
  const history = section("history");
  const properties = (
    <ItemProperties
      detail={detail}
      errors={errors}
      fields={section("customFields")}
      onEdit={{
        status: (status) => void run("status", { type: "set_status", id: node.id, status }),
        priority: (priority) =>
          void run("priority", {
            type: "update_item",
            id: node.id,
            priority: priority === null ? { type: "clear" } : { type: "set", value: priority },
          }),
        startDate: (date) =>
          void run("start_date", {
            type: "update_item",
            id: node.id,
            start_date: date === null ? { type: "clear" } : { type: "set", value: date },
          }),
        dueDate: (date) =>
          void run("due_date", {
            type: "update_item",
            id: node.id,
            due_date: date === null ? { type: "clear" } : { type: "set", value: date },
          }),
        assignees: (persons) =>
          void run("assignees", { type: "set_assignees", id: node.id, persons }),
      }}
      people={lookups.people}
      statuses={lookups.statuses}
      workflow={lookups.workflow}
    />
  );
  const sections = ITEM_DETAIL_SLOTS.filter(
    (slot) => slot !== "history" && slot !== "customFields",
  ).map(section);

  // The sections stay the default view; history is a second tab, whose content is not mounted
  // (and so asks the core for nothing) until it is opened.
  const content = history ? (
    <Tabs defaultValue="details">
      <TabsList size="sm" variant="underline">
        <TabsTab className={TAB} value="details">
          Details
        </TabsTab>
        <TabsTab className={TAB} value="history">
          History
        </TabsTab>
      </TabsList>
      <TabsPanel className="flex flex-col gap-6 pt-4" value="details">
        {sections}
      </TabsPanel>
      <TabsPanel className="pt-4" value="history">
        {history}
      </TabsPanel>
    </Tabs>
  ) : (
    <div className="flex flex-col gap-6">{sections}</div>
  );

  // From a window width of 1280 px the properties are a 256 px rail at the right with a hairline
  // at its left; narrower they sit between the title and the content.
  return (
    <>
      {dropTarget?.(detail)}
      <ItemHeaderBar
        badges={<MarkerBadges markers={markers} />}
        detail={detail}
        onDeleted={onClose}
        pathActions={pathActions}
      />
      <DrawerPanel className="min-h-0 flex-1 touch-auto overflow-y-auto p-0" scrollable={false}>
        <div className="grid min-h-full grid-cols-1 xl:grid-cols-[minmax(0,1fr)_16rem] xl:grid-rows-[auto_1fr]">
          <div className="px-4 pt-4 pb-2 xl:col-start-1 xl:row-start-1">
            {refresh ? (
              <ErrorState
                error={refresh.error}
                onRetry={refresh.retry}
                title="The item could not be refreshed"
              />
            ) : null}
            {lookups.error ? (
              <ErrorState
                error={lookups.error}
                onRetry={lookups.refetch}
                title="The item's properties could not be refreshed"
              />
            ) : null}
            <ItemTitle
              error={errors.title}
              node={node}
              onRename={(title) => run("title", { type: "update_item", id: node.id, title })}
            />
            <ItemMarkerAlerts detail={detail} markers={markers} />
            {read.error ? (
              <ItemMarkersHint className="mt-1" error={read.error} onRetry={read.retry} />
            ) : null}
          </div>
          <aside
            aria-label="Properties"
            className="border-b px-4 py-3 xl:col-start-2 xl:row-span-2 xl:row-start-1 xl:border-s xl:border-b-0 xl:px-3"
            data-slot="item-detail-properties"
          >
            {properties}
          </aside>
          <div className="px-4 pt-2 pb-4 xl:col-start-1 xl:row-start-2">{content}</div>
        </div>
      </DrawerPanel>
    </>
  );
}

function ItemContent({
  itemId,
  slots,
  onClose,
}: {
  itemId: NodeId;
  slots: ItemDetailSlots;
  onClose: () => void;
}) {
  const item = useCoreQuery({ type: "get_item", id: itemId, include_deleted: false }, "item");

  if (item.isPending) {
    return (
      <StateFrame>
        <LoadingDetail />
      </StateFrame>
    );
  }
  if (item.isError && item.data === undefined) {
    return (
      <StateFrame>
        <ErrorState
          error={item.error}
          onRetry={() => void item.refetch()}
          title="The item could not be loaded"
        />
      </StateFrame>
    );
  }
  if (item.data === null) {
    return (
      <StateFrame>
        <EmptyState
          description="This item no longer exists or is deleted."
          icon={SearchXIcon}
          title="Item not found"
        />
      </StateFrame>
    );
  }
  return (
    <ItemBody
      detail={item.data}
      key={item.data.node.id}
      onClose={onClose}
      refresh={item.isError ? { error: item.error, retry: () => void item.refetch() } : null}
      slots={slots}
    />
  );
}

/**
 * The side panel of an item, 720 px wide: open while `itemId` is set, closed by Esc, the close
 * button or a click outside (`onClose`). `slots` fill the sections other features own; the custom
 * fields join the properties, the others are the content.
 */
export function ItemDetailPanel({
  itemId,
  onClose,
  slots = {},
}: {
  itemId: NodeId | undefined;
  onClose: () => void;
  slots?: ItemDetailSlots;
}) {
  return (
    <Drawer
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open={itemId !== undefined}
      position="right"
    >
      <DrawerPopup className="w-full max-w-[720px]">
        <DrawerTitle className="sr-only">Item details</DrawerTitle>
        {itemId !== undefined ? (
          <ItemContent itemId={itemId} key={itemId} onClose={onClose} slots={slots} />
        ) : null}
      </DrawerPopup>
    </Drawer>
  );
}
