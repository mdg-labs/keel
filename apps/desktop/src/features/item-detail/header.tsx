import { useQuery } from "@tanstack/react-query";
import {
  CheckIcon,
  ChevronRightIcon,
  CircleAlertIcon,
  CopyIcon,
  EllipsisIcon,
  Maximize2Icon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import {
  Fragment,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { ItemKey, KindIcon, ShortcutHint } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { DrawerClose } from "@/components/ui/drawer";
import { Input } from "@/components/ui/input";
import { Menu, MenuItem, MenuPopup, MenuSeparator, MenuTrigger } from "@/components/ui/menu";
import { Skeleton } from "@/components/ui/skeleton";
import { bindingOf, stepLabel } from "@/features/commands/keymap";
import { stepOf } from "@/features/commands/shortcuts";
import { DeleteItemDialog } from "@/features/items/delete-item";
import { Delayed } from "@/features/shell/states";
import type { ItemDetail_Serialize, Node_Serialize, NodeId } from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { cn } from "@/lib/utils";
import { ChangeParentItem, ParentMenu, ParentPopover, useParentMove } from "./hierarchy/parent-control";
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

/** How the path of an item opens what it names: the project's page, or an item. */
export type PathActions = {
  onOpenItem: (id: NodeId) => void;
  onOpenProject: (id: NodeId) => void;
};

/**
 * Whether the path is wider than the bar has room for. `spacer` is the empty rest of the bar, so the
 * room for the path is its own width and the spacer's together. `content` names what the path says:
 * the width it needs is measured anew when that changes.
 */
function useTooWide(content: string, spacer: RefObject<HTMLElement | null>) {
  const path = useRef<HTMLElement>(null);
  const [needed, setNeeded] = useState<{ content: string; width: number } | null>(null);
  const [resizes, setResizes] = useState(0);
  const tooWide = needed?.content === content;

  useLayoutEffect(() => {
    const nav = path.current;
    if (!nav) return;
    if (!tooWide) {
      if (nav.scrollWidth > nav.clientWidth) setNeeded({ content, width: nav.scrollWidth });
    } else if (nav.clientWidth + (spacer.current?.clientWidth ?? 0) > needed.width) {
      setNeeded(null);
    }
  }, [content, needed, resizes, spacer, tooWide]);
  useEffect(() => {
    const nav = path.current;
    const rest = spacer.current;
    if (!nav || !rest) return;
    // Every change of size is measured again. The list is watched too: the room may be back to what
    // it was when the observer last looked, with the whole path now in it.
    const observer = new ResizeObserver(() => setResizes((count) => count + 1));
    for (const element of [nav, nav.firstElementChild, rest]) if (element) observer.observe(element);
    return () => observer.disconnect();
  }, [spacer]);

  return [path, tooWide] as const;
}

const CRUMB = "h-7 max-w-full gap-1 px-1.5 font-normal text-ui text-muted-foreground sm:h-7 sm:text-ui";

function openNode(node: Node_Serialize, actions: PathActions) {
  if (node.kind === "project") actions.onOpenProject(node.id);
  else actions.onOpenItem(node.id);
}

/** The "…" crumb: a menu of the crumbs that do not fit the bar. */
function HiddenCrumbs({ nodes, actions }: { nodes: Node_Serialize[]; actions?: PathActions }) {
  return (
    <Menu>
      <WithTooltip label="Show the rest of the path">
        <MenuTrigger
          render={<Button aria-label="Show the rest of the path" className={CRUMB} variant="ghost" />}
        >
          …
        </MenuTrigger>
      </WithTooltip>
      <MenuPopup align="start" className="max-w-72">
        {nodes.map((node) => (
          <MenuItem disabled={!actions} key={node.id} onClick={() => actions && openNode(node, actions)}>
            <span className="min-w-0 break-words">{node.title}</span>
          </MenuItem>
        ))}
      </MenuPopup>
    </Menu>
  );
}

/**
 * The crumbs from the project to the node the item is under, the last with its `menu`. When they do
 * not all fit, the project and the last stay, those between them collapse into one "…" crumb, and
 * what is still too long is truncated.
 */
function Crumbs({
  nodes,
  actions,
  menu,
  spacer,
}: {
  nodes: Node_Serialize[];
  actions?: PathActions;
  menu: ReactNode;
  spacer: RefObject<HTMLElement | null>;
}) {
  const [path, tooWide] = useTooWide(JSON.stringify(nodes.map((node) => node.title)), spacer);
  const last = nodes.length - 1;
  const hidden = tooWide ? nodes.slice(1, last) : [];
  return (
    // The padding keeps the focus rings inside what the overflow clips.
    <nav aria-label="Item path" className="-m-1 min-w-0 shrink overflow-hidden p-1" ref={path}>
      <ol className={cn("flex items-center gap-1 text-muted-foreground text-ui", !tooWide && "w-max")}>
        {nodes.map((node, index) => {
          if (hidden.length > 0 && index > 0 && index < last) {
            return index === 1 ? (
              <Fragment key="hidden">
                <ChevronRightIcon aria-hidden className="size-3.5 shrink-0" />
                <li className="shrink-0">
                  <HiddenCrumbs actions={actions} nodes={hidden} />
                </li>
              </Fragment>
            ) : null;
          }
          return (
            <Fragment key={node.id}>
              {index > 0 ? <ChevronRightIcon aria-hidden className="size-3.5 shrink-0" /> : null}
              <li className={cn("flex items-center", tooWide ? "min-w-0" : "shrink-0")}>
                {actions ? (
                  <Button
                    className={cn(CRUMB, "min-w-0 shrink")}
                    onClick={() => openNode(node, actions)}
                    title={node.title}
                    variant="ghost"
                  >
                    <span className="truncate">{node.title}</span>
                  </Button>
                ) : (
                  <span className="truncate" title={node.title}>
                    {node.title}
                  </span>
                )}
                {index === last ? menu : null}
              </li>
            </Fragment>
          );
        })}
      </ol>
    </nav>
  );
}

/**
 * The project and the epic or task an item is under. Each crumb opens its node when `actions` say
 * how (the project through `onOpenProject`, an item through `onOpenItem`), and is
 * plain text when they do not. `menu` is what the crumb of the direct parent offers.
 */
function Path({
  detail,
  actions,
  menu,
  spacer,
}: {
  detail: ItemDetail_Serialize;
  actions?: PathActions;
  menu: (project: Node_Serialize) => ReactNode;
  spacer: RefObject<HTMLElement | null>;
}) {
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
  const [project] = ancestors.data;
  return (
    <Crumbs
      actions={actions}
      menu={project ? menu(project) : null}
      nodes={ancestors.data}
      spacer={spacer}
    />
  );
}

function CopyKey({ itemKey }: { itemKey: string }) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  return (
    <span className="flex shrink-0 items-center gap-1">
      <WithTooltip label="Copy key">
        <Button
          aria-label={`Copy key ${itemKey}`}
          // The button pulls its icons into the gap, which would draw this one against the key.
          className="h-7 gap-1.5 px-1.5 sm:h-7 [&_svg]:mx-0"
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

/** The keys that open the item of the panel as a page (`panel:open-page` of the keymap). */
const OPEN_PAGE_STEP = bindingOf("panel:open-page")?.keys[0] ?? "";

/** What is drawn above the panel and has keys of its own. */
const ABOVE_PANEL = ["menu", "select", "popover", "dialog", "alert-dialog", "command-dialog"]
  .map((popup) => `[data-slot=${popup}-popup]:not([data-ending-style])`)
  .join(",");

/**
 * The panel's "Open as page" button and its shortcut. The keys are heard while the focus is in the
 * panel itself, or nowhere (a field that was left with Enter) with nothing above the panel: a menu,
 * a list or a dialog above the panel is drawn outside it, and the control that has one open keeps
 * them while the focus is still on it. The field that has the focus is left first, so that what was
 * typed in it is sent as when the panel is closed.
 */
export function OpenPageButton({ onOpen }: { onOpen: () => void }) {
  const button = useRef<HTMLButtonElement>(null);
  const open = useRef(onOpen);
  useLayoutEffect(() => {
    open.current = onOpen;
  });
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || event.isComposing || stepOf(event) !== OPEN_PAGE_STEP) return;
      const panel = button.current?.closest("[data-slot=drawer-popup]");
      const { target } = event;
      if (!(target instanceof Element) || !panel) return;
      const nowhere = target === document.body && document.querySelector(ABOVE_PANEL) === null;
      if (!nowhere && !panel.contains(target)) return;
      if (target.matches("[aria-expanded=true]")) return;
      // Neither the field nor the control under the focus takes the Enter.
      event.preventDefault();
      event.stopPropagation();
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      open.current();
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => document.removeEventListener("keydown", onKeyDown, true);
  }, []);
  return (
    <WithTooltip
      label={
        <>
          Open as page{" "}
          {stepLabel(OPEN_PAGE_STEP).map((key) => (
            <ShortcutHint key={key}>{key}</ShortcutHint>
          ))}
        </>
      }
    >
      <Button aria-label="Open as page" onClick={onOpen} ref={button} size="icon-sm" variant="ghost">
        <Maximize2Icon />
      </Button>
    </WithTooltip>
  );
}

/**
 * The header of an open item, as the panel's bar and the header bar of the item's page both draw
 * it. `frame` places its two parts: the `trail` is the path to the item (its project and what it is
 * under, each opening through `pathActions`), its key, which copies on click, and its kind, and the
 * `menu` is what can be done with the item (move it, or delete it; `onDeleted` runs once it is).
 * The path is also where the parent is changed, from the menu of its last crumb, and why the core
 * refused a move is shown after what `frame` draws. Moving and deleting are disabled in a read-only
 * workspace. `badges` mark what the core found wrong with the item.
 */
export function ItemHeader({
  detail,
  onDeleted,
  pathActions,
  badges,
  frame,
}: {
  detail: ItemDetail_Serialize;
  onDeleted?: () => void;
  pathActions?: PathActions;
  /** The badges of the markers on the item, after its kind. */
  badges?: ReactNode;
  frame: (parts: { trail: ReactNode; menu: ReactNode }) => ReactNode;
}) {
  const { node } = detail;
  const [deleting, setDeleting] = useState(false);
  const readOnly = useReadOnly();
  const move = useParentMove(detail);
  const [picking, setPicking] = useState<"chevron" | "actions" | null>(null);
  // The crumbs are drawn anew for another parent, so a move made from the chevron has to hand the
  // focus to the chevron that replaces it. The move is noted before it is sent: the item under its
  // new parent can be read before the move is answered, and the chevron drawn then takes the focus
  // before the page does.
  const [moved, setMoved] = useState<{ item: NodeId; parent: NodeId } | null>(null);
  const focusTaken = useCallback(() => setMoved(null), []);
  const moveFromChevron = {
    ...move,
    move: async (parent: NodeId) => {
      const sent = { item: node.id, parent };
      setMoved(sent);
      const done = await move.move(parent);
      if (!done) setMoved((noted) => (noted === sent ? null : noted));
      return done;
    },
  };
  const opener = useRef<HTMLElement | null>(null);
  const actionsTrigger = useRef<HTMLButtonElement>(null);
  const anchor = useRef<HTMLDivElement>(null);
  const spacer = useRef<HTMLDivElement>(null);
  const pickParent = (by: "chevron" | "actions", from: HTMLElement | null) => {
    opener.current = from;
    setPicking(by);
  };
  const menu = (
    <Menu>
      <WithTooltip label="Item actions">
        <MenuTrigger
          render={
            <Button aria-label="Item actions" ref={actionsTrigger} size="icon-sm" variant="ghost" />
          }
        >
          <EllipsisIcon />
        </MenuTrigger>
      </WithTooltip>
      <MenuPopup align="end" finalFocus={picking === null}>
        <ChangeParentItem label="Move to…" move={move} onClick={() => pickParent("actions", actionsTrigger.current)} />
        <MenuSeparator />
        <MenuItem disabled={readOnly} onClick={() => setDeleting(true)} variant="destructive">
          <Trash2Icon />
          Delete…
        </MenuItem>
      </MenuPopup>
    </Menu>
  );
  const trail = (
    <>
      <div className="flex min-w-0 shrink items-center" ref={anchor}>
        <Path
          actions={pathActions}
          detail={detail}
          menu={(project) => (
            <ParentMenu
              detail={detail}
              move={moveFromChevron}
              onChangeParent={(from) => pickParent("chevron", from)}
              onFocusTaken={focusTaken}
              picking={picking !== null}
              project={project}
              takeFocus={moved?.item === node.id && moved.parent === detail.parent}
            />
          )}
          spacer={spacer}
        />
      </div>
      <ChevronRightIcon aria-hidden className="-mx-0.5 size-3.5 shrink-0 text-muted-foreground" />
      <CopyKey itemKey={node.key} />
      {node.kind === "project" ? null : <KindIcon kind={node.kind} />}
      {badges}
      <div aria-hidden className="min-w-0 flex-1" ref={spacer} />
    </>
  );
  return (
    <>
      {frame({ trail, menu })}
      {move.error ? (
        <p className="shrink-0 border-b px-4 py-1.5 text-destructive-foreground text-xs" role="alert">
          {move.error}
        </p>
      ) : null}
      <ParentPopover
        anchor={anchor}
        detail={detail}
        move={picking === "chevron" ? moveFromChevron : move}
        onClose={() => setPicking(null)}
        open={picking !== null}
        opener={opener}
      />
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
