import type { NodeId } from "@/lib/bindings.gen";
import { attachmentsSlot } from "./attachments/attachments-section";
import { dependenciesSlot } from "./dependencies/dependencies-section";
import { descriptionSlot } from "./description/description-section";
import { customFieldsSlot } from "./fields/fields-section";
import { hierarchySlot } from "./hierarchy/hierarchy";
import { historySlot } from "./history-tab";
import type { ItemDetailSlots } from "./item-content";

/** Where what an item names is opened: the panel and the page of an item each say their own way. */
export type ItemNavigation = {
  onOpenItem: (id: NodeId) => void;
  onOpenProject: (id: NodeId) => void;
  onOpenProjectSettings: (id: NodeId) => void;
};

/** The sections of an item, the same in the panel and on the page. */
export function itemSlots({ onOpenItem, onOpenProject, onOpenProjectSettings }: ItemNavigation): ItemDetailSlots {
  return {
    description: descriptionSlot(),
    attachments: attachmentsSlot(),
    customFields: customFieldsSlot({ onOpenProjectSettings }),
    dependencies: dependenciesSlot({ onOpenItem }),
    history: historySlot(),
    hierarchy: hierarchySlot({ onOpenItem, onOpenProject }),
  };
}
