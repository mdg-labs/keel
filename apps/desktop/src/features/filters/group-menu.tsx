import {
  BanIcon,
  CircleDotIcon,
  ListTreeIcon,
  Rows3Icon,
  ShapesIcon,
  SignalIcon,
  UserIcon,
} from "lucide-react";
import type { ComponentType } from "react";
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

const GROUP_ICONS: Record<GroupBy, ComponentType> = {
  status: CircleDotIcon,
  assignee: UserIcon,
  priority: SignalIcon,
  kind: ShapesIcon,
  parent: ListTreeIcon,
};

const NONE = "none";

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
          <MenuRadioItem value={NONE}>
            <BanIcon />
            No grouping
          </MenuRadioItem>
          {GROUP_BYS.map((by) => {
            const Icon = GROUP_ICONS[by];
            return (
              <MenuRadioItem key={by} value={by}>
                <Icon />
                {GROUP_LABELS[by]}
              </MenuRadioItem>
            );
          })}
        </MenuRadioGroup>
      </MenuPopup>
    </Menu>
  );
}
