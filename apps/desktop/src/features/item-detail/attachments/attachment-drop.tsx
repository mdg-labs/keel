import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef, useState } from "react";
import type { NodeId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useAddAttachments } from "./use-attachments";

/**
 * Takes the files dropped on the detail panel, or on the page of an item, and attaches them to
 * `node`, on whichever tab it is. It sits in the panel or the page and draws over it while files are
 * above it. The webview reports drops with their paths and in physical pixels; a drop counts when
 * the panel or the page is what is under the pointer, so not beside it and not on a dialog above
 * it. A read-only workspace takes none.
 */
export function AttachmentDrop({ node }: { node: NodeId }) {
  const root = useRef<HTMLDivElement>(null);
  const readOnly = useReadOnly();
  const { add } = useAddAttachments(node);
  const [over, setOver] = useState(false);

  useEffect(() => {
    if (readOnly) return;
    let active = true;
    let stop: (() => void) | undefined;
    // Only a drag that brought files is one to say anything about.
    let files = false;

    const overPanel = ({ x, y }: { x: number; y: number }) => {
      const panel = root.current?.closest("[data-slot=drawer-popup], [data-slot=item-page]");
      const under = document.elementFromPoint(x / window.devicePixelRatio, y / window.devicePixelRatio);
      return panel?.contains(under) === true;
    };

    async function listen() {
      const unlisten = await getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "leave") {
          setOver(false);
          return;
        }
        if (payload.type === "enter") files = payload.paths.length > 0;
        const inside = overPanel(payload.position);
        if (payload.type === "drop") {
          setOver(false);
          if (inside && payload.paths.length > 0) add(payload.paths);
          return;
        }
        setOver(files && inside);
      });
      if (active) stop = unlisten;
      else unlisten();
    }

    listen().catch((error: unknown) => {
      console.error("Keel: cannot listen for dropped files", error);
    });
    return () => {
      active = false;
      stop?.();
      setOver(false);
    };
  }, [add, readOnly]);

  return (
    <div
      className={
        over
          ? "pointer-events-none absolute inset-0 z-10 flex items-end justify-center p-4 ring-2 ring-brand-ring ring-inset"
          : "hidden"
      }
      data-slot="attachment-drop"
      ref={root}
    >
      {over ? <p className="rounded-control border bg-popover px-2 py-1 text-ui">Drop files to attach</p> : null}
    </div>
  );
}
