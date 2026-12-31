import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLinkIcon } from "lucide-react";
import { type ComponentProps, useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { JsonValue } from "@/lib/bindings.gen";
import { GHOST_FIELD, NoValue, ValueButton, WithTooltip } from "../property-row";
import { type EditorProps, isOpenableUrl, splitAddress, useDraft, valueName } from "./field-value";
import { useInPlace } from "./in-place";

/**
 * Opens `url` in the system browser. The value comes from the document, and it is opened only
 * when `isOpenableUrl` accepts it (a lower-case `http://` or `https://` prefix with a host, and
 * no whitespace or control character, which the capability of the window would let through,
 * `capabilities/default.json`); it is sent exactly as it was checked. The webview itself never
 * navigates to it.
 */
export async function openInBrowser(url: string): Promise<void> {
  if (!isOpenableUrl(url)) throw new Error("Only http and https addresses are opened.");
  await openUrl(url);
}

/**
 * An address on one line. Where it does not fit, the middle of the path is cut first and the end
 * of the address stays. A host that does not fit either is cut at its start (the right-to-left box
 * puts the ellipsis there), never at its end: the end says whose site it is.
 */
function Address({ address }: { address: string }) {
  const [host, middle, end] = splitAddress(address);
  return (
    <span className="flex min-w-0 flex-1 overflow-hidden whitespace-pre" data-slot="address">
      <span className="min-w-0 truncate" data-part="host" dir="rtl">
        <bdi dir="ltr">{host}</bdi>
      </span>
      {/*
       * Takes only the room the host and the end leave. Where that is less than its text, it keeps
       * enough for its ellipsis; `calc-size` keeps that minimum from widening a shorter text.
       */}
      {middle ? (
        <span className="min-w-[calc-size(max-content,min(size,2em))] max-w-max grow basis-0 truncate" data-part="middle">
          {middle}
        </span>
      ) : null}
      <span className="shrink-0" data-part="end">
        {end}
      </span>
    </span>
  );
}

/**
 * The address as a value button, with the whole of it in a tooltip. The tooltip hangs on a box
 * around the button, so that a disabled button still shows it. The box is there without an
 * address too: the button, which may have the focus, stays the same one when a refusal empties it.
 */
function AddressValue({
  name,
  address,
  ...props
}: { name: string; address: string } & ComponentProps<typeof Button>) {
  return (
    <Tooltip>
      <TooltipTrigger render={<span className="flex min-w-0 flex-1" />}>
        <ValueButton
          aria-label={valueName(name, address || null)}
          className="w-full min-w-0 shrink pr-1 aria-invalid:border-destructive/36"
          {...props}
        >
          {address ? <Address address={address} /> : <NoValue />}
        </ValueButton>
      </TooltipTrigger>
      {address ? <TooltipPopup className="max-w-96 break-all">{address}</TooltipPopup> : null}
    </Tooltip>
  );
}

/**
 * A URL field: the address as a value button that becomes an input on activation and, while the
 * item holds one that may be opened (`isOpenableUrl`), a button that opens it in the system
 * browser. Nothing is opened except by that click, and only the address the item holds: the button
 * opens nothing from the moment an edit is sent until the stored address has changed (or the edit
 * was refused), since the address on show is not the stored one then. It only says so
 * (`aria-disabled`) and can still take the focus, as it is where Tab goes from the field whose
 * leaving sends the edit.
 */
export function UrlEditor({ field, value, onSet, invalid, disabled }: EditorProps<string>) {
  const draft = useDraft(value);
  const [openError, setOpenError] = useState<string | null>(null);
  // The stored address at the time an edit was sent; it is over when the stored address differs.
  const [sentOver, setSentOver] = useState<string | null>(null);
  if (sentOver !== null && sentOver !== value) setSentOver(null);
  const saving = sentOver !== null;
  const place = useInPlace({ disabled, onLeave: () => void commit(), onCancel: draft.reset });

  async function set(next: JsonValue | null) {
    setSentOver(value);
    let accepted = false;
    try {
      accepted = await onSet(next);
      return accepted;
    } finally {
      if (!accepted) setSentOver(null);
    }
  }

  // The open button goes with an address that cannot be opened; the focus on it goes to the value.
  const opener = useCallback((box: HTMLSpanElement) => {
    return () => {
      if (box.contains(document.activeElement)) place.value.ref.current?.focus();
    };
  }, [place.value.ref]);

  async function commit() {
    if (disabled || place.cancelled.current || draft.value === value) return;
    if (!(await set(draft.value === "" ? null : draft.value))) draft.reset();
  }

  async function open() {
    if (saving) return;
    setOpenError(null);
    try {
      await openInBrowser(value);
    } catch (error) {
      setOpenError(error instanceof Error ? error.message : String(error));
    }
  }

  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-1">
        {place.editing ? (
          <Input
            {...place.field}
            aria-invalid={invalid}
            aria-label={field.name}
            className={GHOST_FIELD}
            onChange={(event) => draft.edit(event.target.value)}
            placeholder="None"
            size="sm"
            type="url"
            value={draft.value}
          />
        ) : (
          <AddressValue
            {...place.value}
            address={draft.value}
            aria-invalid={invalid}
            disabled={disabled}
            name={field.name}
          />
        )}
        {isOpenableUrl(value) ? (
          <span className="flex" ref={opener}>
            <WithTooltip label="Open in the browser">
              <Button
                aria-disabled={saving}
                aria-label={`Open ${field.name} in the browser`}
                className="aria-disabled:opacity-64"
                onClick={() => void open()}
                size="icon-sm"
                variant="ghost"
              >
                <ExternalLinkIcon />
              </Button>
            </WithTooltip>
          </span>
        ) : null}
      </div>
      {openError ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {openError}
        </p>
      ) : null}
    </div>
  );
}
