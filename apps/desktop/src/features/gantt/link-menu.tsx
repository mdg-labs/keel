import { UnlinkIcon } from "lucide-react";
import { useMemo } from "react";
import { Menu, MenuItem, MenuPopup } from "@/components/ui/menu";
import { useReadOnly } from "@/lib/read-only";

/** A link that was asked for its menu, and where in the window. */
export type LinkMenuTarget = { id: string; x: number; y: number };

/**
 * The menu of a link on the chart (docs/design.md sections 6.7 and 6.12): one item, "Remove
 * dependency", which sends `RemoveDependency` and whose toast offers Undo. It opens where the
 * pointer was and closes with the choice or Esc; the item is disabled in a read-only workspace.
 */
export function LinkMenu({
  target,
  onClose,
  onRemove,
}: {
  target: LinkMenuTarget | null;
  onClose: () => void;
  onRemove: (id: string) => void;
}) {
  const readOnly = useReadOnly();
  // Where the menu opens: a point, which is what a context menu is anchored to.
  const anchor = useMemo(
    () =>
      target === null
        ? null
        : { getBoundingClientRect: () => new DOMRect(target.x, target.y, 0, 0) },
    [target],
  );
  return (
    <Menu
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      open={target !== null}
    >
      <MenuPopup align="start" anchor={anchor} aria-label="Dependency" side="bottom" sideOffset={0}>
        <MenuItem
          disabled={readOnly}
          onClick={() => {
            if (target !== null) onRemove(target.id);
          }}
          variant="destructive"
        >
          <UnlinkIcon />
          Remove dependency
        </MenuItem>
      </MenuPopup>
    </Menu>
  );
}
