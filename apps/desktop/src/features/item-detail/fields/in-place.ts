import { type FocusEvent, type KeyboardEvent, useLayoutEffect, useRef, useState } from "react";

/**
 * A value that becomes a field on activation: `value` goes to the button that shows it at rest,
 * `field` to the input that takes its place while `editing`. Enter ends the editing and gives the
 * focus back to the button; Escape does the same without sending (`cancelled` holds, `onCancel`
 * runs); a field that is left ends it where the focus went. `onLeave` runs when the input loses
 * the focus, also when it is the window that does, which keeps the field as it is.
 */
export function useInPlace({
  disabled,
  onLeave,
  onCancel,
}: {
  disabled: boolean;
  onLeave?: () => void;
  onCancel: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  const cancelled = useRef(false);

  useLayoutEffect(() => {
    if (editing || !refocus.current) return;
    refocus.current = false;
    button.current?.focus();
  }, [editing]);

  return {
    editing: editing && !disabled,
    cancelled,
    value: {
      ref: button,
      onClick: () => {
        cancelled.current = false;
        setEditing(true);
      },
    },
    field: {
      autoFocus: true,
      onFocus: (event: FocusEvent<HTMLInputElement>) => event.currentTarget.select(),
      onBlur: (event: FocusEvent<HTMLInputElement>) => {
        onLeave?.();
        if (document.activeElement !== event.currentTarget) setEditing(false);
      },
      onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) {
          // Without this the same key press would activate the button that gets the focus.
          event.preventDefault();
          refocus.current = true;
          event.currentTarget.blur();
        }
        if (event.key === "Escape") {
          // Also while composing: the panel must not take the key as its own.
          event.stopPropagation();
          if (event.nativeEvent.isComposing) return;
          event.preventDefault();
          cancelled.current = true;
          refocus.current = true;
          onCancel();
          setEditing(false);
        }
      },
    },
  };
}
