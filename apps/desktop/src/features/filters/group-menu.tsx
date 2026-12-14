import { Rows3Icon } from "lucide-react";
import { Menu, MenuPopup, MenuRadioGroup, MenuRadioItem, MenuTrigger } from "@/components/ui/menu";
import { ToolbarButton, ToolbarControlContent, ToolbarTip } from "./toolbar-control";
import { GROUP_BYS, type GroupBy } from "./url";

export const GROUP_LABELS: Record<GroupBy, string> = {
  status: "Status",
  assignee: "Assignee",
  priority: "Priority",
  kind: "Kind",
  parent: "Parent",
};

const NONE = "none";

/** The 32 px items of the menu pattern (docs/design.md section 6.7), in UI size. */
const MENU_ITEM = "text-ui sm:min-h-8 sm:text-ui";

/** The toolbar's Group control: what the list is grouped by, if anything, shown by name next to it. */
export function GroupMenu({
  group,
  onChange,
}: {
  group: GroupBy | null;
  onChange: (group: GroupBy | null) => void;
}) {
  return (
    <Menu>
      <ToolbarTip
        tip="Group items"
        trigger={<MenuTrigger render={<ToolbarButton active={group !== null} />} />}
      >
        <ToolbarControlContent
          icon={<Rows3Icon className="size-3.5" />}
          name="Group"
          setting={group ? GROUP_LABELS[group] : undefined}
        />
      </ToolbarTip>
      <MenuPopup align="end">
        <MenuRadioGroup
          onValueChange={(value) =>
            onChange(GROUP_BYS.find((candidate) => candidate === value) ?? null)
          }
          value={group ?? NONE}
        >
          <MenuRadioItem className={MENU_ITEM} value={NONE}>No grouping</MenuRadioItem>
          {GROUP_BYS.map((by) => (
            <MenuRadioItem className={MENU_ITEM} key={by} value={by}>
              {GROUP_LABELS[by]}
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuPopup>
    </Menu>
  );
}
