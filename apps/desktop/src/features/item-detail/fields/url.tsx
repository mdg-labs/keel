import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLinkIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { WithTooltip } from "../property-row";
import { type EditorProps, isOpenableUrl } from "./field-value";
import { TextEditor } from "./text-number";

/**
 * Opens `url` in the system browser. The value comes from the document, so it is opened only when
 * the core reads it as a URL and it starts with a lower-case `http://` or `https://`, which is
 * what the capability of the window lets through (`capabilities/default.json`, matched
 * case-sensitively); it is sent exactly as it was checked. The webview itself never navigates to it.
 */
export async function openInBrowser(url: string): Promise<void> {
  if (!isOpenableUrl(url)) throw new Error("Only http and https addresses are opened.");
  await openUrl(url);
}

/**
 * A URL field: an input for the address and, while the item holds one, a button that opens it in
 * the system browser. Nothing is opened except by that click.
 */
export function UrlEditor({ field, value, onSet, invalid }: EditorProps<string>) {
  const [openError, setOpenError] = useState<string | null>(null);

  async function open() {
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
        <TextEditor field={field} invalid={invalid} onSet={onSet} type="url" value={value} />
        {isOpenableUrl(value) ? (
          <WithTooltip label="Open in the browser">
            <Button
              aria-label={`Open ${field.name} in the browser`}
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
