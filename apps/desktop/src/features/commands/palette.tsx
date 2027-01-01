import { useQueryClient } from "@tanstack/react-query";
import { useNavigate, useParams, useRouter, useRouterState } from "@tanstack/react-router";
import { SearchXIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { ShortcutHint } from "@/components/marks";
import { useTheme } from "@/components/theme-provider";
import {
  Command,
  CommandCollection,
  CommandDialog,
  CommandDialogPopup,
  CommandEmpty,
  CommandFooter,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandList,
  CommandPanel,
  CommandShortcut,
} from "@/components/ui/command";
import { Spinner } from "@/components/ui/spinner";
import { startImport } from "@/features/import/import";
import { ImportDialog } from "@/features/import/import-dialog";
import { openItemPageById } from "@/features/item-detail/open-page";
import { useReadOnlyReason } from "@/features/import/read-only-reason";
import { CreateItemDialog } from "@/features/items/create-item-dialog";
import { CreateProjectDialog } from "@/features/projects/create-project-dialog";
import { exportToFile, useIsExporting } from "@/features/projects/export";
import {
  type ProjectView,
  readRecentItems,
  storeRecentItem,
} from "@/features/shell/device-state";
import { EmptyState } from "@/features/shell/states";
import { backUpWorkspace } from "@/features/workspaces/backup";
import { useRestoreBackup } from "@/features/workspaces/restore";
import { useReadOnly } from "@/lib/read-only";
import { useBuiltinActions } from "./builtin-actions";
import { bindingOf } from "./keymap";
import { ItemLine, type PaletteItem, useItemResults, ItemsStatus } from "./item-results";
import { type Action, type ActionContext, filterActions } from "./registry";
import { useRegisteredActions } from "./registry-context";
import { ShortcutsDialog } from "./shortcuts-dialog";
import { stepOf, useShortcuts } from "./shortcuts";

type Entry = { value: string; label: string } & (
  | { kind: "action"; action: Action }
  | { kind: "item"; item: PaletteItem }
);
type Group = { value: string; items: Entry[] };

/** The keys that open the highlighted item as a page (`palette:open-page` of the keymap). */
const OPEN_PAGE_STEP = bindingOf("palette:open-page")?.keys[0] ?? "";

const itemEntry = (item: PaletteItem): Entry => ({
  kind: "item",
  value: `item:${item.id}`,
  label: `${item.key} ${item.title}`,
  item,
});

/** The entries under their headings: the items first, then the actions in the order they are registered. */
function groupsOf(itemHeading: string, items: PaletteItem[], actions: Action[]): Group[] {
  const groups: Group[] = [];
  if (items.length > 0) groups.push({ value: itemHeading, items: items.map(itemEntry) });
  for (const action of actions) {
    const entry: Entry = { kind: "action", value: `action:${action.id}`, label: action.title, action };
    const group = groups.find((candidate) => candidate.value === action.group);
    if (group) group.items.push(entry);
    else groups.push({ value: action.group, items: [entry] });
  }
  return groups;
}

function Palette({
  context,
  workspaceId,
  onClose,
  onOpenPage,
}: {
  context: ActionContext;
  workspaceId: string;
  onClose: () => void;
  onOpenPage: (itemId: string) => void;
}) {
  const [text, setText] = useState("");
  // Read once: the palette is mounted afresh each time it opens and when the workspace changes
  // (see `session` and the key of `Palette`).
  const [recent] = useState(() => readRecentItems(workspaceId));
  const registered = useRegisteredActions();
  const results = useItemResults(text);

  const available = useMemo(
    () => registered.filter((action) => action.isAvailable?.(context) ?? true),
    [registered, context],
  );
  const actions = filterActions(available, text);
  const items = results.state === "ready" ? results.items : results.state === "idle" ? recent : [];
  const groups = groupsOf(results.state === "idle" ? "Recent items" : "Items", items, actions);
  const nothing = groups.length === 0 && (results.state === "idle" || results.state === "ready");

  const list = useRef<HTMLDivElement>(null);
  const chosen = (item: PaletteItem) => {
    storeRecentItem(workspaceId, {
      id: item.id,
      key: item.key,
      title: item.title,
      kind: item.kind,
    });
    onClose();
  };
  const open = (item: PaletteItem) => {
    chosen(item);
    void context.navigate({
      to: ".",
      search: (previous) => ({ ...previous, item: item.id }),
    });
  };

  return (
    <Command items={groups} mode="none" onValueChange={setText} value={text}>
      <CommandInput
        aria-label="Search items or run a command"
        onKeyDown={(event) => {
          // The list runs a row for Enter alone, so the row it highlights is read from it.
          if (event.nativeEvent.isComposing || stepOf(event) !== OPEN_PAGE_STEP) return;
          const id = list.current?.querySelector<HTMLElement>("[data-highlighted][data-item]")?.dataset.item;
          const item = items.find((candidate) => candidate.id === id);
          if (!item) return;
          event.preventDefault();
          chosen(item);
          onOpenPage(item.id);
        }}
        placeholder="Search items or run a command"
      />
      <ItemsStatus results={results} />
      {nothing ? (
        <CommandEmpty className="not-empty:p-0">
          <EmptyState
            description="Try other words, or the key of an item."
            icon={SearchXIcon}
            size="compact"
            title="No matches"
          />
        </CommandEmpty>
      ) : null}
      <CommandPanel>
        <CommandList ref={list}>
          {(group: Group) => (
            <CommandGroup items={group.items} key={group.value}>
              <CommandGroupLabel>{group.value}</CommandGroupLabel>
              <CommandCollection>
                {(entry: Entry) => {
                  if (entry.kind === "item") {
                    return (
                      <CommandItem
                        data-item={entry.item.id}
                        key={entry.value}
                        onClick={() => open(entry.item)}
                        value={entry}
                      >
                        <ItemLine item={entry.item} />
                      </CommandItem>
                    );
                  }
                  const busy = entry.action.isBusy?.(context) ?? false;
                  const reason = entry.action.disabledReason?.(context) ?? null;
                  return (
                    <CommandItem
                      disabled={busy || reason !== null}
                      key={entry.value}
                      onClick={() => {
                        onClose();
                        entry.action.run(context);
                      }}
                      value={entry}
                    >
                      {busy ? (
                        <Spinner className="size-3.5 shrink-0 text-muted-foreground" />
                      ) : entry.action.icon ? (
                        <entry.action.icon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                      ) : null}
                      {reason === null ? (
                        <span className="ms-2 truncate">{entry.action.title}</span>
                      ) : (
                        <span className="ms-2 flex min-w-0 flex-col">
                          <span className="truncate">{entry.action.title}</span>
                          <span className="text-muted-foreground text-xs">{reason}</span>
                        </span>
                      )}
                      {entry.action.shortcut ? (
                        <CommandShortcut className="flex gap-1">
                          {entry.action.shortcut.map((key) => (
                            <ShortcutHint key={key}>{key}</ShortcutHint>
                          ))}
                        </CommandShortcut>
                      ) : null}
                    </CommandItem>
                  );
                }}
              </CommandCollection>
            </CommandGroup>
          )}
        </CommandList>
      </CommandPanel>
      <CommandFooter>
        <span className="flex items-center gap-3">
          <span className="flex items-center gap-1">
            <ShortcutHint>↑</ShortcutHint>
            <ShortcutHint>↓</ShortcutHint>
            Move
          </span>
          <span className="flex items-center gap-1">
            <ShortcutHint>Enter</ShortcutHint>
            Run
          </span>
          <span className="flex items-center gap-1">
            <ShortcutHint>Esc</ShortcutHint>
            Close
          </span>
        </span>
      </CommandFooter>
    </Command>
  );
}

const PROJECT_VIEW_PATH = /^\/projects\/[^/]+\/(list|board|calendar|gantt)\/?$/;

/**
 * The command palette: the dialog that Ctrl+K and the sidebar button open, the built-in actions
 * it registers, the dialogs those actions open (the shortcuts dialog among them), and the shortcut
 * layer that runs the actions by their keys. The registry it lists is the one above it
 * (`ActionRegistryProvider`), so a feature registers its actions without knowing the palette.
 */
export function CommandPalette({
  open,
  onOpenChange,
  workspaceId,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  workspaceId: string;
}) {
  const navigate = useNavigate();
  const router = useRouter();
  const { projectId } = useParams({ strict: false });
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const { resolvedTheme, setTheme } = useTheme();
  const readOnly = useReadOnly();
  const readOnlyReason = useReadOnlyReason();
  const client = useQueryClient();
  const restoreBackup = useRestoreBackup();
  const isExporting = useIsExporting();
  const [creatingItemIn, setCreatingItemIn] = useState<string | null>(null);
  const [creatingProject, setCreatingProject] = useState(false);
  const [showingShortcuts, setShowingShortcuts] = useState(false);
  // Each opening starts a palette of its own, also one that comes while the last is still closing.
  const [session, setSession] = useState(0);
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setSession(session + 1);
  }
  useBuiltinActions();

  // Focus returns to what had it before the palette opened: the dialog has no trigger of its own
  // to give it back to.
  const returnTo = useRef<HTMLElement | null>(null);
  // A palette that opened again while the last was closing keeps the focus it took.
  const isOpen = useRef(open);
  // Set while the palette closes to open an item's page, which takes the focus itself.
  const toPage = useRef(false);
  useEffect(() => {
    isOpen.current = open;
    if (open) toPage.current = false;
  }, [open]);
  useEffect(() => {
    const remember = () => {
      const focused = document.activeElement;
      if (focused instanceof HTMLElement && !focused.closest("[data-slot=command-dialog-popup]")) {
        returnTo.current = focused;
      }
    };
    remember();
    document.addEventListener("focusin", remember);
    return () => document.removeEventListener("focusin", remember);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key.toLowerCase() !== "k" ||
        !(event.ctrlKey || event.metaKey) ||
        event.altKey ||
        event.shiftKey ||
        event.isComposing
      ) {
        return;
      }
      event.preventDefault();
      onOpenChange(!open);
    };
    // In the capture phase, so that a field that handles the key itself does not keep it.
    document.addEventListener("keydown", onKeyDown, true);
    return () => document.removeEventListener("keydown", onKeyDown, true);
  }, [open, onOpenChange]);

  const view = PROJECT_VIEW_PATH.exec(pathname)?.[1] as ProjectView | undefined;
  const context: ActionContext = {
    projectId,
    view: view ?? null,
    readOnly,
    readOnlyReason,
    navigate,
    toggleTheme: () => setTheme(resolvedTheme === "dark" ? "light" : "dark"),
    openCreateItem: setCreatingItemIn,
    openCreateProject: () => setCreatingProject(true),
    openShortcuts: () => setShowingShortcuts(true),
    backUpWorkspace: () => void backUpWorkspace(client),
    restoreBackup,
    exportToFile: (target) => void exportToFile(client, target),
    isExporting,
    importCsv: (project) => void startImport(client, project),
  };
  useShortcuts(context, !open && creatingItemIn === null && !creatingProject && !showingShortcuts);

  return (
    <>
      <CommandDialog onOpenChange={onOpenChange} open={open}>
        <CommandDialogPopup
          aria-label="Command palette"
          finalFocus={() => (isOpen.current || toPage.current ? false : returnTo.current)}
        >
          <Palette
            context={context}
            key={`${workspaceId}:${session}`}
            onClose={() => onOpenChange(false)}
            onOpenPage={(itemId) => {
              toPage.current = true;
              void openItemPageById(router, itemId);
            }}
            workspaceId={workspaceId}
          />
        </CommandDialogPopup>
      </CommandDialog>
      {creatingItemIn === null ? null : (
        <CreateItemDialog
          onOpenChange={(next) => {
            if (!next) setCreatingItemIn(null);
          }}
          open
          projectId={creatingItemIn}
        />
      )}
      <CreateProjectDialog
        onCreated={(created) => {
          if (created === null) return;
          void navigate({ to: "/projects/$projectId/list", params: { projectId: created } });
        }}
        onOpenChange={setCreatingProject}
        open={creatingProject}
      />
      <ShortcutsDialog onOpenChange={setShowingShortcuts} open={showingShortcuts} />
      <ImportDialog />
    </>
  );
}
