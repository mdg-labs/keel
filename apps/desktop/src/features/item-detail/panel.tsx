import { SearchXIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Drawer, DrawerPanel, DrawerPopup, DrawerTitle } from "@/components/ui/drawer";
import { Skeleton } from "@/components/ui/skeleton";
import { MarkerBadges } from "@/features/markers/marker-badge";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";
import { ItemHeader, OpenPageButton, PanelBar } from "./header";
import {
  dropTargetOf,
  ItemAlerts,
  type ItemDetailSlots,
  ItemHeading,
  ItemSections,
  pathActionsOf,
  useItemBody,
} from "./item-content";
import { ItemChips } from "./properties";
import { EditedItemKey } from "./use-item-edits";

/** The widths of the chips a loading panel stands in for: status, priority, assignees and both dates. */
const CHIP_SKELETONS = ["w-20", "w-20", "w-24", "w-24", "w-24"];

/** What the panel shows while it loads: the shape of the title, of the chips and of the description. */
function LoadingDetail() {
  return (
    <Delayed>
      <div aria-label="Loading item" className="flex flex-col gap-4" role="status">
        <Skeleton className="h-7 w-2/3" />
        <div className="flex flex-wrap gap-1.5">
          {CHIP_SKELETONS.map((width, chip) => (
            <Skeleton className={`h-5.5 rounded-control ${width}`} key={chip} />
          ))}
        </div>
        <div className="flex flex-col gap-2">
          <Skeleton className="h-3 w-20" />
          <Skeleton className="h-28 w-full" />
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
  onOpenPage,
}: {
  detail: ItemDetail_Serialize;
  /** The last read of the item failed while the item on show is an earlier answer. */
  refresh: { error: CoreError; retry: () => void } | null;
  slots: ItemDetailSlots;
  onClose: () => void;
  onOpenPage?: (detail: ItemDetail_Serialize) => void;
}) {
  const body = useItemBody(detail);
  const { lookups, markers } = body;

  // The full error replaces the panel only while there is nothing to show.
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

  return (
    <>
      {dropTargetOf(slots, detail)}
      <ItemHeader
        badges={<MarkerBadges markers={markers} />}
        detail={detail}
        frame={({ trail, menu }) => (
          <PanelBar
            actions={
              <>
                {menu}
                {onOpenPage ? <OpenPageButton onOpen={() => onOpenPage(detail)} /> : null}
              </>
            }
          >
            {trail}
          </PanelBar>
        )}
        onDeleted={onClose}
        pathActions={pathActionsOf(slots)}
      />
      <DrawerPanel className="min-h-0 flex-1 touch-auto overflow-y-auto p-0" scrollable={false}>
        <div className="flex flex-col gap-3 p-4">
          <div className="flex flex-col gap-2">
            <ItemHeading body={body} detail={detail} refresh={refresh} />
            <ItemChips
              detail={detail}
              errors={body.errors}
              onEdit={body.onEdit}
              people={lookups.people}
              statuses={lookups.statuses}
              workflow={lookups.workflow}
            />
            <ItemAlerts
              detail={detail}
              markers={markers}
              markersRead={body.markersRead}
              setTab={body.setTab}
            />
          </div>
          <ItemSections
            detail={detail}
            fieldsOf={lookups.people}
            setTab={body.setTab}
            slots={slots}
            tab={body.tab}
          />
        </div>
      </DrawerPanel>
    </>
  );
}

function ItemContent({
  itemId,
  slots,
  onClose,
  onOpenPage,
}: {
  itemId: NodeId;
  slots: ItemDetailSlots;
  onClose: () => void;
  onOpenPage?: (detail: ItemDetail_Serialize) => void;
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
    <EditedItemKey.Provider value={item.data.node.key}>
      <ItemBody
        detail={item.data}
        key={item.data.node.id}
        onClose={onClose}
        onOpenPage={onOpenPage}
        refresh={item.isError ? { error: item.error, retry: () => void item.refetch() } : null}
        slots={slots}
      />
    </EditedItemKey.Provider>
  );
}

/**
 * The side panel of an item, 720 px wide and one column: open while `itemId` is set, closed by
 * Esc, the close button or a click outside (`onClose`). `slots` fill the sections other features
 * own; the custom fields are the rows of the "Fields" section. The view behind is dimmed and not
 * blurred, so that it can still be read. `onOpenPage` adds the button and the shortcut that open
 * the shown item as a page. With `finalFocus` false the focus is not given back, once the panel has
 * closed, to what had it before the panel opened.
 */
export function ItemDetailPanel({
  itemId,
  onClose,
  onOpenPage,
  finalFocus,
  slots = {},
}: {
  itemId: NodeId | undefined;
  onClose: () => void;
  onOpenPage?: (detail: ItemDetail_Serialize) => void;
  finalFocus?: boolean;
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
      <DrawerPopup
        backdropProps={{ className: "backdrop-blur-none" }}
        className="w-full max-w-[720px]"
        finalFocus={finalFocus}
      >
        <DrawerTitle className="sr-only">Item details</DrawerTitle>
        {itemId !== undefined ? (
          <ItemContent
            itemId={itemId}
            key={itemId}
            onClose={onClose}
            onOpenPage={onOpenPage}
            slots={slots}
          />
        ) : null}
      </DrawerPopup>
    </Drawer>
  );
}
