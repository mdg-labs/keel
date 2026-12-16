import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLinkIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import type { JsonValue } from "@/lib/bindings.gen";
import { WithTooltip } from "../property-row";
import { type EditorProps, isOpenableUrl } from "./field-value";
import { TextEditor } from "./text-number";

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
 * A URL field: an input for the address and, while the item holds one, a button that opens it in
 * the system browser. Nothing is opened except by that click, and only the address the item holds:
 * the button is disabled from the moment an edit is sent until the stored address has changed (or
 * the edit was refused), since the address on show is not the stored one then.
 */
export function UrlEditor({ field, value, onSet, invalid, disabled }: EditorProps<string>) {
  const [openError, setOpenError] = useState<string | null>(null);
  // The stored address at the time an edit was sent; it is over when the stored address differs.
  const [sentOver, setSentOver] = useState<string | null>(null);
  if (sentOver !== null && sentOver !== value) setSentOver(null);
  const saving = sentOver !== null;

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
        <TextEditor
          disabled={disabled}
          field={field}
          invalid={invalid}
          onSet={set}
          type="url"
          value={value}
        />
        {isOpenableUrl(value) ? (
          <WithTooltip label="Open in the browser">
            <Button
              aria-label={`Open ${field.name} in the browser`}
              disabled={saving}
              onClick={() => void open()}
              size="icon-sm"
              variant="ghost"
            >
              <ExternalLinkIcon />
            </Button>
          </WithTooltip>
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
