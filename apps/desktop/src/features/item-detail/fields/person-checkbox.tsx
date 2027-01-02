import { EllipsisIcon } from "lucide-react";
import { useId, useRef } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { PersonEditor } from "@/features/items/editors/assignees";
import type { PersonId, Person_Serialize } from "@/lib/bindings.gen";
import { GHOST_FIELD, NoValue, WithTooltip } from "../property-row";
import type { EditorProps } from "./field-value";

/**
 * Keeps the person field quiet and as high as the other values (28 px): no chevron, and its clear
 * button only while the field is pointed at or has the focus.
 */
const QUIET_COMBOBOX =
  "[&_input]:h-6.5 [&_input]:leading-6.5 [&_[data-slot=combobox-clear]]:opacity-0 focus-within:[&_[data-slot=combobox-clear]]:opacity-80 hover:[&_[data-slot=combobox-clear]]:opacity-80 [&_[data-slot=combobox-trigger]]:hidden";

/** A person field: the person the value names, or none. */
export function PersonFieldEditor({
  field,
  value,
  people,
  onSet,
  invalid,
  disabled,
}: EditorProps<PersonId | null> & { people: ReadonlyMap<PersonId, Person_Serialize> }) {
  return (
    <div className={QUIET_COMBOBOX}>
      <PersonEditor
        className={GHOST_FIELD}
        disabled={disabled}
        invalid={invalid}
        label={field.name}
        onChange={(person) => void onSet(person)}
        people={people}
        value={value}
      />
    </div>
  );
}

/**
 * A checkbox field. Unchecking stores `false`, which is a value; "Clear value" in the row's menu
 * removes the value, so that an item with no value (which reads "None") is told from one that
 * holds `false`. That "None" is the box's accessible description, as both are announced unchecked.
 */
export function CheckboxEditor({ field, value, onSet, invalid, disabled }: EditorProps<boolean | null>) {
  const box = useRef<HTMLButtonElement>(null);
  // Set by the choice that removes the menu's button, so that the focus goes to the box instead.
  const cleared = useRef(false);
  const noValue = useId();
  return (
    // The box starts where the text of a value button does.
    <div className="group/value flex min-h-7 items-center gap-2 pl-[9px]">
      <Checkbox
        aria-describedby={value === null ? noValue : undefined}
        aria-invalid={invalid}
        aria-label={field.name}
        checked={value === true}
        disabled={disabled}
        onCheckedChange={(checked) => void onSet(checked)}
        ref={box}
      />
      {value === null ? (
        <span className="text-ui" id={noValue}>
          <NoValue />
        </span>
      ) : (
        <Menu
          onOpenChange={(open) => {
            if (open) cleared.current = false;
          }}
        >
          <WithTooltip label={`${field.name} actions`}>
            <MenuTrigger
              render={
                <Button
                  aria-label={`${field.name} actions`}
                  className="ml-auto opacity-0 focus-visible:opacity-100 group-hover/value:opacity-100 data-popup-open:opacity-100"
                  disabled={disabled}
                  size="icon-sm"
                  variant="ghost"
                />
              }
            >
              <EllipsisIcon />
            </MenuTrigger>
          </WithTooltip>
          <MenuPopup align="end" finalFocus={() => (cleared.current ? box.current : true)}>
            <MenuItem
              onClick={() => {
                cleared.current = true;
                void onSet(null);
              }}
            >
              Clear value
            </MenuItem>
          </MenuPopup>
        </Menu>
      )}
    </div>
  );
}
