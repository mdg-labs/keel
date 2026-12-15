import { useQuery } from "@tanstack/react-query";
import {
  CheckIcon,
  ChevronRightIcon,
  CircleAlertIcon,
  CopyIcon,
  EllipsisIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import { Fragment, type ReactNode, useRef, useState } from "react";
import { ItemKey, KindIcon, ShortcutHint } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { DrawerClose } from "@/components/ui/drawer";
import { Input } from "@/components/ui/input";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Skeleton } from "@/components/ui/skeleton";
import { DeleteItemDialog } from "@/features/items/delete-item";
import { Delayed } from "@/features/shell/states";
import type { ItemDetail_Serialize, Node_Serialize, NodeId } from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { WithTooltip } from "./property-row";

/** The tree has four levels, so a chain longer than this is not one. */
const MAX_DEPTH = 4;

/**
 * The nodes above an item, from its project down to the node it is shown under. The key starts
 * with a `get_item` query so that a change to any item refreshes the chain (`core-events.ts`).
 */
export function useAncestors(detail: ItemDetail_Serialize) {
  const { parent, project } = detail;
  return useQuery<Node_Serialize[], CoreError>({
    queryKey: [
      CORE_QUERY_KEY,
      { type: "get_item", id: parent, include_deleted: false },
      "ancestors",
      project,
    ],
    queryFn: async () => {
      const chain: Node_Serialize[] = [];
      let id: NodeId = parent;
      for (let depth = 0; depth < MAX_DEPTH; depth += 1) {
        if (id === project) {
          const root = await ask({ type: "get_project", id }, "project");
          if (root === null) throw new Error("This item's project no longer exists.");
          return [root, ...chain];
        }
        const ancestor = await ask({ type: "get_item", id, include_deleted: false }, "item");
        if (ancestor === null) throw new Error(`An ancestor of this item (${id}) no longer exists.`);
        chain.unshift(ancestor.node);
        id = ancestor.parent;
      }
      throw new Error("This item's parents do not lead to its project.");
    },
  });
}

/** How the path of an item opens what it names: the project's page, or an item in the panel. */
export type PathActions = {
  onOpenItem: (id: NodeId) => void;
  onOpenProject: (id: NodeId) => void;
};

/**
 * The project and the epic or task an item is under. Each crumb opens its node when `actions` say
 * how (the project through `onOpenProject`, an item in the panel through `onOpenItem`), and is
 * plain text when they do not.
 */
function Path({ detail, actions }: { detail: ItemDetail_Serialize; actions?: PathActions }) {
  const ancestors = useAncestors(detail);
  if (ancestors.isError) {
    return (
      <span className="flex min-w-0 shrink items-center gap-1.5 text-xs" role="alert">
        <CircleAlertIcon aria-hidden className="size-3.5 shrink-0 text-destructive-foreground" />
        <span className="shrink-0 text-foreground">The path of the item could not be loaded</span>
        <span className="truncate text-muted-foreground" title={ancestors.error.message}>
          {ancestors.error.message}
        </span>
        <Button className="shrink-0" onClick={() => void ancestors.refetch()} size="xs" variant="outline">
          Try again
        </Button>
      </span>
    );
  }
  if (ancestors.isPending) {
    return (
      <Delayed>
        <Skeleton aria-label="Loading the path of the item" className="h-4 w-32" role="status" />
      </Delayed>
    );
  }
  return (
    <nav aria-label="Item path" className="min-w-0 shrink">
      <ol className="flex min-w-0 items-center gap-1 text-muted-foreground text-ui">
        {ancestors.data.map((node, index) => (
          <Fragment key={node.id}>
            {index > 0 ? (
              <ChevronRightIcon aria-hidden className="size-3.5 shrink-0" />
            ) : null}
            <li className="min-w-0 truncate" title={node.title}>
              {actions ? (
                <Button
                  className="h-7 max-w-full gap-1 px-1.5 font-normal text-ui text-muted-foreground sm:h-7 sm:text-ui"
                  onClick={() =>
                    node.kind === "project" ? actions.onOpenProject(node.id) : actions.onOpenItem(node.id)
                  }
                  variant="ghost"
                >
                  <span className="truncate">{node.title}</span>
                </Button>
              ) : (
                node.title
              )}
            </li>
          </Fragment>
        ))}
      </ol>
    </nav>
  );
}

function CopyKey({ itemKey }: { itemKey: string }) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  return (
    <span className="flex shrink-0 items-center gap-1">
      <WithTooltip label="Copy key">
        <Button
          aria-label={`Copy key ${itemKey}`}
          className="h-7 gap-1 px-1.5 sm:h-7"
          onClick={() => {
            navigator.clipboard.writeText(itemKey).then(
              () => setState("copied"),
              () => setState("failed"),
            );
          }}
          variant="ghost"
        >
          <ItemKey>{itemKey}</ItemKey>
          {state === "copied" ? <CheckIcon className="size-3.5" /> : <CopyIcon className="size-3.5" />}
        </Button>
      </WithTooltip>
      <span aria-live="polite" className="text-muted-foreground text-xs">
        {state === "copied" ? "Copied" : state === "failed" ? "Could not copy" : ""}
      </span>
    </span>
  );
}

/** The close button of the panel: 28 px, ghost, named, and showing Esc, which closes it too. */
export function CloseButton() {
  return (
    <WithTooltip
      label={
        <>
          Close <ShortcutHint>Esc</ShortcutHint>
        </>
      }
    >
      <DrawerClose render={<Button aria-label="Close" size="icon-sm" variant="ghost" />}>
        <XIcon />
      </DrawerClose>
    </WithTooltip>
  );
}

/** The panel's header bar, 44 px: `children` on the left, `actions` and the close button on the right. */
export function PanelBar({ children, actions }: { children?: ReactNode; actions?: ReactNode }) {
  return (
    <header
      className="flex h-11 shrink-0 items-center gap-2 border-b ps-4 pe-2"
      data-slot="item-panel-bar"
    >
      <div className="flex min-w-0 flex-1 items-center gap-2">{children}</div>
      <div className="flex shrink-0 items-center gap-1">
        {actions}
        <CloseButton />
      </div>
    </header>
  );
}

/**
 * The header bar of an open item: the path to it (its project and what it is under, each opening
 * through `pathActions`), its key, which copies on click, and its kind; on the right a menu of
 * what can be done with the item (so far, delete it, which is disabled in a read-only workspace;
 * `onDeleted` runs once it is) and close.
 * `badges` mark what the core found wrong with the item.
 */
export function ItemHeaderBar({
  detail,
  onDeleted,
  pathActions,
  badges,
}: {
  detail: ItemDetail_Serialize;
  onDeleted?: () => void;
  pathActions?: PathActions;
  /** The badges of the markers on the item, after its kind. */
  badges?: ReactNode;
}) {
  const { node } = detail;
  const [deleting, setDeleting] = useState(false);
  const readOnly = useReadOnly();
  return (
    <>
      <PanelBar
        actions={
          <Menu>
            <WithTooltip label="Item actions">
              <MenuTrigger render={<Button aria-label="Item actions" size="icon-sm" variant="ghost" />}>
                <EllipsisIcon />
              </MenuTrigger>
            </WithTooltip>
            <MenuPopup align="end">
              <MenuItem disabled={readOnly} onClick={() => setDeleting(true)} variant="destructive">
                <Trash2Icon />
                Delete…
              </MenuItem>
            </MenuPopup>
          </Menu>
        }
      >
        <Path actions={pathActions} detail={detail} />
        <ChevronRightIcon aria-hidden className="-mx-0.5 size-3.5 shrink-0 text-muted-foreground" />
        <CopyKey itemKey={node.key} />
        {node.kind === "project" ? null : <KindIcon kind={node.kind} />}
        {badges}
      </PanelBar>
      {deleting ? (
        <DeleteItemDialog item={node} onClose={() => setDeleting(false)} onDeleted={onDeleted} />
      ) : null}
    </>
  );
}

/**
 * The title of an item, a borderless field in Item title size that shows its border on focus. It
 * is edited in place: what is being typed stays when the item is refetched, and is sent when the
 * field loses focus or Enter is pressed (not an Enter that confirms an input method's candidate).
 * In a read-only workspace it is read-only: the title stays selectable and nothing is sent.
 */
export function ItemTitle({
  node,
  onRename,
  error,
}: {
  node: Node_Serialize;
  /** Sends the new title; false when the core refused it. */
  onRename: (title: string) => Promise<boolean>;
  error?: string;
}) {
  const readOnly = useReadOnly();
  const [draft, setDraft] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState<{ title: string; updatedAt: number } | null>(null);
  // Counts the edits of the field, so that a refusal can tell whether the user typed since a title was sent.
  const edits = useRef(0);

  // A sent title is shown until the refetch brings it (or any later change of the item).
  const pending =
    submitted && node.title !== submitted.title && node.audit.updated_at === submitted.updatedAt
      ? submitted.title
      : null;

  async function commit() {
    if (draft === null || readOnly) return;
    const title = draft.trim();
    setDraft(null);
    if (title === node.title) return;
    const sent = { title, updatedAt: node.audit.updated_at };
    const editsAtSend = edits.current;
    setSubmitted(sent);
    if (!(await onRename(title))) {
      setSubmitted((current) => (current === sent ? null : current));
      // A title that was typed or reverted since is what the user wants to see, not the refused one.
      if (edits.current === editsAtSend) setDraft(title);
    }
  }

  return (
    <div className="flex flex-col gap-1">
      <Input
        aria-invalid={error ? true : undefined}
        aria-label="Title"
        className="border-transparent bg-transparent text-item-title leading-7 shadow-none before:hidden has-focus-visible:border-ring has-focus-visible:bg-background sm:text-item-title dark:bg-transparent dark:has-focus-visible:bg-background [&_input]:font-semibold [&_input]:leading-7"
        onBlur={() => void commit()}
        onChange={(event) => {
          edits.current += 1;
          setDraft(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur();
          if (event.key === "Escape" && draft !== null) {
            event.stopPropagation();
            edits.current += 1;
            setDraft(null);
          }
        }}
        readOnly={readOnly}
        value={draft ?? pending ?? node.title}
      />
      {error ? (
        <p className="px-2 text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
