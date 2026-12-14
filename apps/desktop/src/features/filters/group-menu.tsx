import { Button } from "@/components/ui/button";
import { Menu, MenuPopup, MenuRadioGroup, MenuRadioItem, MenuTrigger } from "@/components/ui/menu";
import { GROUP_BYS, type GroupBy } from "./url";

export const GROUP_LABELS: Record<GroupBy, string> = {
  status: "Status",
  assignee: "Assignee",
  priority: "Priority",
  kind: "Kind",
  parent: "Parent",
};

const NONE = "none";

/** What the list is grouped by, if anything. */
export function GroupMenu({
  group,
  onChange,
}: {
  group: GroupBy | null;
  onChange: (group: GroupBy | null) => void;
}) {
  return (
    <Menu>
      <MenuTrigger render={<Button size="sm" variant="outline" />}>
        {group ? `Group: ${GROUP_LABELS[group]}` : "Group"}
      </MenuTrigger>
      <MenuPopup align="end">
        <MenuRadioGroup
          onValueChange={(value) =>
            onChange(GROUP_BYS.find((candidate) => candidate === value) ?? null)
          }
          value={group ?? NONE}
        >
          <MenuRadioItem value={NONE}>No grouping</MenuRadioItem>
          {GROUP_BYS.map((by) => (
            <MenuRadioItem key={by} value={by}>
              {GROUP_LABELS[by]}
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuPopup>
    </Menu>
  );
}
