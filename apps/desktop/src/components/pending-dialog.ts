import { useState } from "react";

/**
 * `onOpenChange` for a dialog whose command is running: a request to close is ignored while
 * `pending`, so that the answer of the command always reaches the dialog that sent it. A request
 * to open, and every request once the command is answered, goes through.
 */
export function closeUnlessPending(
  pending: boolean,
  onOpenChange: (open: boolean) => void,
): (open: boolean) => void {
  return (open) => {
    if (open || !pending) onOpenChange(open);
  };
}

/**
 * The pending state of a dialog whose form runs the command: the form sets it around the command
 * and the dialog hands it to `closeUnlessPending`. `pending` also disables Cancel and the close
 * button.
 */
export function usePendingDialog(onOpenChange: (open: boolean) => void) {
  const [pending, setPending] = useState(false);
  return { pending, setPending, onOpenChange: closeUnlessPending(pending, onOpenChange) };
}
