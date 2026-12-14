import type { ReactNode } from "react";
import { Drawer, DrawerPanel, DrawerPopup, DrawerTitle } from "@/components/ui/drawer";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { ItemHeader } from "./header";
import { ItemProperties } from "./properties";
import { useDetailLookups } from "./use-detail-lookups";
import { useItemEdits } from "./use-item-edits";

/** The sections later items fill, in the order the panel shows them. */
export const ITEM_DETAIL_SLOTS = ["hierarchy", "customFields", "description", "history"] as const;
export type ItemDetailSlot = (typeof ITEM_DETAIL_SLOTS)[number];
/** A section is its content, or a function of the item when the content depends on it. */
export type ItemDetailSlots = Partial<
  Record<ItemDetailSlot, ReactNode | ((detail: ItemDetail_Serialize) => ReactNode)>
>;

function LoadingDetail() {
  return (
    <div aria-label="Loading item" className="flex flex-col gap-3" role="status">
      <Skeleton className="h-4 w-24" />
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
    </div>
  );
}

function ItemBody({
  detail,
  slots,
  onClose,
}: {
  detail: ItemDetail_Serialize;
  slots: ItemDetailSlots;
  onClose: () => void;
}) {
  const lookups = useDetailLookups(detail.project);
  const { run, errors } = useItemEdits();
  const { node } = detail;

  if (lookups.error) {
    return (
      <ErrorState
        error={lookups.error}
        onRetry={lookups.refetch}
        title="The item's properties could not be loaded"
      />
    );
  }
  if (lookups.isPending) return <LoadingDetail />;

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
  const details = (
    <>
      <ItemProperties
        detail={detail}
        errors={errors}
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
      {ITEM_DETAIL_SLOTS.filter((slot) => slot !== "history").map(section)}
    </>
  );

  // The properties and the sections stay the default view; history is a second tab, whose
  // content is not mounted (and so asks the core for nothing) until it is opened.
  return (
    <div className="flex flex-col gap-6">
      <ItemHeader
        error={errors.title}
        node={node}
        onDeleted={onClose}
        onRename={(title) => run("title", { type: "update_item", id: node.id, title })}
      />
      {history ? (
        <Tabs defaultValue="details">
          <TabsList variant="underline">
            <TabsTab value="details">Details</TabsTab>
            <TabsTab value="history">History</TabsTab>
          </TabsList>
          <TabsPanel className="flex flex-col gap-6" value="details">
            {details}
          </TabsPanel>
          <TabsPanel value="history">{history}</TabsPanel>
        </Tabs>
      ) : (
        details
      )}
    </div>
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

  if (item.isPending) return <LoadingDetail />;
  if (item.isError) {
    return (
      <ErrorState
        error={item.error}
        onRetry={() => void item.refetch()}
        title="The item could not be loaded"
      />
    );
  }
  if (item.data === null) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Item not found</EmptyTitle>
          <EmptyDescription>This item no longer exists or is deleted.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }
  return <ItemBody detail={item.data} key={item.data.node.id} onClose={onClose} slots={slots} />;
}

/**
 * The side panel of an item: open while `itemId` is set, closed by Esc, the close button or a
 * click outside (`onClose`). `slots` fill the sections other features own.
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
      <DrawerPopup className="max-w-xl" showCloseButton>
        <DrawerTitle className="sr-only">Item details</DrawerTitle>
        <DrawerPanel>
          {itemId !== undefined ? (
            <ItemContent itemId={itemId} key={itemId} onClose={onClose} slots={slots} />
          ) : null}
        </DrawerPanel>
      </DrawerPopup>
    </Drawer>
  );
}
