// What the panel of an item and its page are both made of, so that the two cannot drift.
import { type MouseEvent, type ReactNode, useState } from "react";
import { flushSync } from "react-dom";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { ItemMarkerAlerts } from "@/features/markers/item-marker-alert";
import { ItemMarkersHint } from "@/features/markers/marker-badge";
import { type ItemMarkers, useItemMarkers } from "@/features/markers/use-item-markers";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, Person_Serialize, PersonId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { ItemTitle, type PathActions } from "./header";
import { ItemFieldsSection, propertyEdits } from "./properties";
import { useDetailLookups } from "./use-detail-lookups";
import { useItemEdits } from "./use-item-edits";

/** The sections later items fill, in the order the item shows them. */
export const ITEM_DETAIL_SLOTS = ["description", "hierarchy", "dependencies", "attachments", "customFields", "history"] as const;
export type ItemDetailSlot = (typeof ITEM_DETAIL_SLOTS)[number];
type SlotFunction = (detail: ItemDetail_Serialize) => ReactNode;
/**
 * A section is its content, or a function of the item when the content depends on it. The
 * hierarchy's function may also say how the path in the header opens the nodes it names
 * (`pathActions`); without it the path is plain text. The attachments' function may also give what
 * takes the dropped files (`dropTarget`), which is drawn over the panel or the page itself, so that
 * it is there on every tab.
 */
export type ItemDetailSlots = Partial<
  Record<Exclude<ItemDetailSlot, "hierarchy" | "attachments">, ReactNode | SlotFunction>
> & {
  hierarchy?: ReactNode | (SlotFunction & { pathActions?: PathActions });
  attachments?: ReactNode | (SlotFunction & { dropTarget?: SlotFunction });
};

export function pathActionsOf({ hierarchy }: ItemDetailSlots): PathActions | undefined {
  return typeof hierarchy === "function" ? hierarchy.pathActions : undefined;
}

export function dropTargetOf({ attachments }: ItemDetailSlots, detail: ItemDetail_Serialize): ReactNode {
  return typeof attachments === "function" ? attachments.dropTarget?.(detail) : null;
}

/** The content of one slot for an item, in its section; nothing for a slot that is not filled. */
export function ItemSlot({
  slot,
  slots,
  detail,
}: {
  slot: ItemDetailSlot;
  slots: ItemDetailSlots;
  detail: ItemDetail_Serialize;
}) {
  const given = slots[slot];
  const content = typeof given === "function" ? given(detail) : given;
  return content ? <section data-slot={`item-detail-${slot}`}>{content}</section> : null;
}

/** What an item that has been read is edited and shown with, wherever it is shown. */
export function useItemBody(detail: ItemDetail_Serialize) {
  const lookups = useDetailLookups(detail.project);
  const { run, errors } = useItemEdits();
  const read = useItemMarkers([[detail.node.id]]);
  const [tab, setTab] = useState("details");
  return {
    lookups,
    run,
    errors,
    onEdit: propertyEdits(detail.node.id, run),
    markers: read.byItem.get(detail.node.id),
    markersRead: read,
    tab,
    setTab,
  };
}

export type ItemBodyState = ReturnType<typeof useItemBody>;

/**
 * The reads that failed while an earlier answer is on show, and the title under them. A failed
 * refresh of what was loaded is shown beside the editors, which stay mounted with what is typed in
 * them.
 */
export function ItemHeading({
  detail,
  refresh,
  body: { lookups, errors, run },
}: {
  detail: ItemDetail_Serialize;
  /** The last read of the item failed while the item on show is an earlier answer. */
  refresh: { error: CoreError; retry: () => void } | null;
  body: ItemBodyState;
}) {
  const { node } = detail;
  return (
    <>
      {refresh ? (
        <ErrorState error={refresh.error} onRetry={refresh.retry} title="The item could not be refreshed" />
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
    </>
  );
}

/** The alerts of the item's markers, each with its fix, and the failed read of them. */
export function ItemAlerts({
  detail,
  markers,
  markersRead,
  setTab,
}: {
  detail: ItemDetail_Serialize;
  markers: ItemMarkers | undefined;
  markersRead: ItemBodyState["markersRead"];
  setTab: (tab: string) => void;
}) {
  // A fix offered by a marker alert works on what the Details tab holds, and that content is not
  // mounted while History is shown.
  function showDetails(event: MouseEvent) {
    if ((event.target as Element).closest("button")) flushSync(() => setTab("details"));
  }
  return (
    <>
      <div className="empty:hidden" onClickCapture={showDetails}>
        <ItemMarkerAlerts detail={detail} markers={markers} />
      </div>
      {markersRead.error ? <ItemMarkersHint error={markersRead.error} onRetry={markersRead.retry} /> : null}
    </>
  );
}

/** The tabs are compact controls: 28 px high, in UI size (docs/design.md sections 3 and 4). */
const TAB = "h-7 text-ui sm:h-7 sm:text-ui";

/**
 * The sections of the item, under the tabs "Details" and "History". The custom fields are the last
 * section of Details, unless `fieldsOf` is left out: the page shows them in its rail instead.
 * History is not mounted (and so asks the core for nothing) until its tab is opened.
 */
export function ItemSections({
  detail,
  slots,
  fieldsOf,
  tab,
  setTab,
}: {
  detail: ItemDetail_Serialize;
  slots: ItemDetailSlots;
  /** The people the "Fields" section names who created and changed the item with. */
  fieldsOf?: ReadonlyMap<PersonId, Person_Serialize>;
  tab: string;
  setTab: (tab: string) => void;
}) {
  const sections = ITEM_DETAIL_SLOTS.filter((slot) => slot !== "history").map((slot) => {
    if (slot !== "customFields") return <ItemSlot detail={detail} key={slot} slot={slot} slots={slots} />;
    if (!fieldsOf) return null;
    const given = slots.customFields;
    return (
      <section data-slot="item-detail-customFields" key={slot}>
        <ItemFieldsSection detail={detail} people={fieldsOf}>
          {typeof given === "function" ? given(detail) : given}
        </ItemFieldsSection>
      </section>
    );
  });
  if (!slots.history) return <div className="flex flex-col gap-6">{sections}</div>;
  return (
    <Tabs onValueChange={(next) => setTab(next as string)} value={tab}>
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
        <ItemSlot detail={detail} slot="history" slots={slots} />
      </TabsPanel>
    </Tabs>
  );
}
