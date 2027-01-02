import { ChevronDownIcon, CornerLeftUpIcon, FolderInputIcon } from "lucide-react";
import { type RefObject, useEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Popover, PopoverPopup, PopoverTitle } from "@/components/ui/popover";
import { ParentPicker } from "@/features/items/parent-picker";
import type { ItemDetail_Serialize, Node_Serialize, NodeId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { KEPT_FOCUS } from "../open-page";
import { WithTooltip } from "../property-row";
import { useItemEdits } from "../use-item-edits";

/**
 * The move of an item to another parent, to the end of its children. `error` is why the core
 * refused the last one, and `disabled` holds while one runs and in a read-only workspace.
 */
export function useParentMove(detail: ItemDetail_Serialize) {
  const { run, errors, pending } = useItemEdits();
  const readOnly = useReadOnly();
  return {
    /** False when the core refused the move. */
    move: (parent: NodeId) =>
      run("parent", {
        type: "move_item",
        id: detail.node.id,
        new_parent: parent,
        place: { type: "last" },
      }),
    error: errors.parent,
    disabled: readOnly || pending,
  };
}

export type ParentMove = ReturnType<typeof useParentMove>;

/** The entry of a menu that opens the parent picker. */
export function ChangeParentItem({
  label,
  move,
  onClick,
}: {
  label: string;
  move: ParentMove;
  onClick: () => void;
}) {
  return (
    <MenuItem disabled={move.disabled} onClick={onClick}>
      <FolderInputIcon />
      {label}
    </MenuItem>
  );
}

/**
 * The menu of the direct parent's crumb, opened from the chevron next to it: choose another parent
 * and, for an item under another item, move it up to the project.
 */
export function ParentMenu({
  detail,
  project,
  move,
  picking,
  onChangeParent,
  takeFocus,
  onFocusTaken,
}: {
  detail: ItemDetail_Serialize;
  project: Node_Serialize;
  move: ParentMove;
  /** The picker is open, so the closing menu leaves the focus to it. */
  picking: boolean;
  /** Opens the picker; it gives the focus back to `opener` when it closes. */
  onChangeParent: (opener: HTMLElement | null) => void;
  /** A move made from the chevron of the crumb this one replaces is done: the focus belongs here. */
  takeFocus: boolean;
  onFocusTaken: () => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!takeFocus) return;
    const take = () => {
      const focused = document.activeElement;
      // Lost with the old chevron (nothing, what holds this one, or the page that took it because
      // nothing had it) or still in a closing popup. Anywhere else, the user has moved it.
      const lost = !focused || focused.contains(trigger.current) || focused.hasAttribute(KEPT_FOCUS);
      if (lost || focused.closest("[data-closed]")) {
        trigger.current?.focus();
      }
      onFocusTaken();
    };
    // Two frames on: the panel takes the focus of a removed control for itself in the next frame,
    // which it may only ask for after this effect has run.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(take);
    });
    return () => cancelAnimationFrame(frame);
  }, [takeFocus, onFocusTaken]);
  // The hierarchy rule of the core: only a subtask cannot sit directly under its project.
  const allowedAtTop = detail.node.kind !== "subtask";
  return (
    <Menu>
      <WithTooltip label="Parent options">
        <MenuTrigger
          render={
            <Button
              aria-label="Parent options"
              className="size-5 sm:size-5"
              ref={trigger}
              size="icon-xs"
              variant="ghost"
            />
          }
        >
          <ChevronDownIcon />
        </MenuTrigger>
      </WithTooltip>
      <MenuPopup align="start" className="max-w-72" finalFocus={!picking}>
        <ChangeParentItem label="Change parent…" move={move} onClick={() => onChangeParent(trigger.current)} />
        {detail.parent === detail.project ? null : (
          <MenuItem disabled={move.disabled || !allowedAtTop} onClick={() => void move.move(detail.project)}>
            <CornerLeftUpIcon />
            <span className="flex min-w-0 flex-col">
              <span className="break-words">Move to the top of {project.title}</span>
              {allowedAtTop ? null : (
                <span className="text-muted-foreground text-xs">A subtask goes under a task.</span>
              )}
            </span>
          </MenuItem>
        )}
      </MenuPopup>
    </Menu>
  );
}

/** The parent picker in a popover at the breadcrumb; it closes once a parent is chosen. */
export function ParentPopover({
  detail,
  move,
  open,
  onClose,
  anchor,
  opener,
}: {
  detail: ItemDetail_Serialize;
  move: ParentMove;
  open: boolean;
  onClose: () => void;
  anchor: RefObject<HTMLElement | null>;
  /** What takes the focus back when the popover closes. */
  opener: RefObject<HTMLElement | null>;
}) {
  return (
    <Popover
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      open={open}
    >
      <PopoverPopup align="start" anchor={anchor} className="w-80" finalFocus={opener}>
        <div
          className="flex flex-col gap-2"
          onKeyDownCapture={(event) => {
            // The combobox keeps an Escape for itself to clear its field, also with its list closed.
            if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
            if ((event.target as HTMLElement).getAttribute("aria-expanded") !== "false") return;
            event.preventDefault();
            event.stopPropagation();
            onClose();
          }}
        >
          <PopoverTitle className="text-ui">Change parent</PopoverTitle>
          <ParentPicker
            autoFocus
            disabled={move.disabled}
            item={detail.node}
            onChange={(parent) => {
              onClose();
              void move.move(parent);
            }}
            projectId={detail.project}
            value={detail.parent}
          />
        </div>
      </PopoverPopup>
    </Popover>
  );
}
