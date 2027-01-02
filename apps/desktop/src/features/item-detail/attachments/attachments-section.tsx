import { DownloadIcon, ExternalLinkIcon, FileIcon, XIcon } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { formatRelative, formatTimestamp, isRepresentableTime } from "@/features/history/format-time";
import { useNow } from "@/features/history/use-now";
import { Delayed, ErrorState } from "@/features/shell/states";
import { formatSize } from "@/features/workspaces/backup";
import type { AttachmentRef, ItemDetail_Serialize, PersonId, Sha256Hex } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { PanelSection, PanelSectionAdd } from "../panel-section";
import { WithTooltip } from "../property-row";
import { AttachmentDrop } from "./attachment-drop";
import {
  useAddAttachments,
  useAttachmentFiles,
  useMissingAttachments,
  useRemoveAttachment,
} from "./use-attachments";

function AttachmentRow({
  attachment,
  addedBy,
  missing,
  readOnly,
  removing,
  onOpen,
  onSave,
  onRemove,
}: {
  attachment: AttachmentRef;
  addedBy: string;
  missing: boolean;
  readOnly: boolean;
  removing: boolean;
  onOpen: () => Promise<void>;
  onSave: () => Promise<void>;
  onRemove: () => void;
}) {
  const now = useNow();
  const [busy, setBusy] = useState<"open" | "save" | null>(null);
  const { file_name: name, added_at: addedAt } = attachment;

  async function run(kind: "open" | "save", action: () => Promise<void>) {
    setBusy(kind);
    try {
      await action();
    } finally {
      setBusy(null);
    }
  }

  return (
    <li
      className="group/row flex items-center gap-2 px-2 py-1 hover:bg-accent"
      data-sha256={attachment.sha256}
      data-slot="attachment"
    >
      <FileIcon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="truncate text-ui" title={name}>
          {name}
        </span>
        <span className="text-muted-foreground text-xs" data-slot="attachment-details">
          {missing ? (
            <span className="text-warning-foreground">File missing from the workspace</span>
          ) : (
            <span className="tabular-nums">{formatSize(attachment.size)}</span>
          )}
          {" · "}
          {addedBy}
          {" · "}
          {isRepresentableTime(addedAt) ? (
            <Tooltip>
              <TooltipTrigger render={<time className="tabular-nums" dateTime={new Date(addedAt).toISOString()} />}>
                {formatRelative(addedAt, now)}
              </TooltipTrigger>
              <TooltipPopup>{formatTimestamp(addedAt)}</TooltipPopup>
            </Tooltip>
          ) : (
            "unknown time"
          )}
        </span>
      </div>
      <span
        className="flex shrink-0 items-center opacity-0 transition-opacity duration-120 focus-within:opacity-100 group-hover/row:opacity-100 has-data-loading:opacity-100"
        data-slot="attachment-actions"
      >
        <WithTooltip label="Open">
          <Button
            aria-label={`Open ${name}`}
            disabled={missing}
            loading={busy === "open"}
            onClick={() => void run("open", onOpen)}
            size="icon-sm"
            variant="ghost"
          >
            <ExternalLinkIcon />
          </Button>
        </WithTooltip>
        <WithTooltip label="Save as…">
          <Button
            aria-label={`Save ${name} as…`}
            disabled={missing}
            loading={busy === "save"}
            onClick={() => void run("save", onSave)}
            size="icon-sm"
            variant="ghost"
          >
            <DownloadIcon />
          </Button>
        </WithTooltip>
        <WithTooltip label="Remove">
          <Button
            aria-label={`Remove ${name}`}
            disabled={readOnly || removing}
            onClick={onRemove}
            size="icon-sm"
            variant="ghost"
          >
            <XIcon />
          </Button>
        </WithTooltip>
      </span>
    </li>
  );
}

/**
 * The files attached to an item, as rows under an "Attachments" section header: name, size, who
 * added it and when, with Open, Save as… and Remove; the header's add action opens the system's
 * file dialog. A removal runs at once and the toast offers Undo. A file the workspace no longer
 * holds is named as such and cannot be opened or saved. A read-only workspace adds and removes
 * nothing.
 */
export function ItemAttachments({ detail }: { detail: ItemDetail_Serialize }) {
  const { node } = detail;
  const { attachments } = node;
  const readOnly = useReadOnly();
  const missing = useMissingAttachments(attachments.map((attachment) => attachment.sha256));
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");
  const { add, pending } = useAddAttachments(node.id);
  const files = useAttachmentFiles(node.id);
  const removal = useRemoveAttachment(node.id);
  const root = useRef<HTMLDivElement>(null);
  /**
   * Where the focus goes once a removed row is gone: the row after it, else the one before it, else
   * the add action; nowhere when the user has focused something outside the section meanwhile.
   */
  const refocus = useRef<{ gone: Sha256Hex; next: Sha256Hex | null } | null>(null);

  useEffect(() => {
    const wanted = refocus.current;
    if (wanted === null || attachments.some((attachment) => attachment.sha256 === wanted.gone)) return;
    refocus.current = null;
    // The focus of a row that left the page is on the body, or on the panel that holds the section.
    const active = document.activeElement;
    if (active && !active.contains(root.current) && !root.current?.contains(active)) return;
    const next = wanted.next
      ? root.current?.querySelector<HTMLElement>(
          `[data-sha256="${wanted.next}"] [data-slot=attachment-actions] button:not(:disabled)`,
        )
      : null;
    (next ?? root.current?.querySelector<HTMLElement>("[data-slot=panel-section-header] button"))?.focus();
  });

  async function remove(attachment: AttachmentRef) {
    const at = attachments.findIndex((other) => other.sha256 === attachment.sha256);
    const next = attachments[at + 1] ?? attachments[at - 1];
    refocus.current = { gone: attachment.sha256, next: next?.sha256 ?? null };
    if (!(await removal.remove(attachment))) refocus.current = null;
  }

  const addedBy = (id: PersonId) => {
    const person = people.data?.find((candidate) => candidate.id === id);
    if (!person) return "unknown person";
    return person.tombstone ? `${person.display_name} (deleted)` : person.display_name;
  };

  let body: ReactNode;
  if (attachments.length === 0) {
    body = null;
  } else if (missing.isError) {
    body = (
      <ErrorState
        error={missing.error}
        onRetry={() => void missing.refetch()}
        title="The attachments could not be loaded"
      />
    );
  } else if (missing.isPending) {
    body = (
      <Delayed>
        <div aria-label="Loading attachments" className="flex flex-col" role="status">
          <Skeleton className="my-1 h-9 w-full" />
          <Skeleton className="my-1 h-9 w-full" />
        </div>
      </Delayed>
    );
  } else {
    body = (
      <ul className="flex flex-col divide-y">
        {attachments.map((attachment) => (
          <AttachmentRow
            addedBy={addedBy(attachment.added_by)}
            attachment={attachment}
            key={attachment.sha256}
            missing={missing.data.includes(attachment.sha256)}
            onOpen={() => files.open(attachment)}
            onRemove={() => void remove(attachment)}
            onSave={() => files.save(attachment)}
            readOnly={readOnly}
            removing={removal.pending}
          />
        ))}
      </ul>
    );
  }

  return (
    <div data-slot="item-attachments" ref={root}>
      <PanelSection
        action={
          <PanelSectionAdd
            disabled={readOnly}
            label="Add attachment"
            loading={pending}
            onClick={() => add("dialog")}
          />
        }
        count={attachments.length > 0 ? attachments.length : undefined}
        title="Attachments"
      >
        {body}
      </PanelSection>
    </div>
  );
}

/**
 * The `attachments` slot of the detail panel: the section, and with `dropTarget` what takes the
 * files dropped anywhere on the panel.
 */
export function attachmentsSlot() {
  return Object.assign((detail: ItemDetail_Serialize): ReactNode => <ItemAttachments detail={detail} />, {
    dropTarget: (detail: ItemDetail_Serialize): ReactNode => <AttachmentDrop node={detail.node.id} />,
  });
}
