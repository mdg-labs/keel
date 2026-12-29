import type { UseNavigateResult } from "@tanstack/react-router";
import type { LucideIcon } from "lucide-react";
import type { ImportProject } from "@/features/import/import";
import type { ExportTarget } from "@/features/projects/export";
import type { ProjectView } from "@/features/shell/device-state";

/**
 * What an action may read and do when it is offered and run: where the app is and the few things
 * only the shell can do. The palette builds one on every render, so an action never holds a stale
 * route.
 */
export type ActionContext = {
  /** The project of the page that is open, or `undefined` outside a project. */
  projectId: string | undefined;
  /** The view of the project that is open: `null` on a page that is not its list or its board. */
  view: ProjectView | null;
  /** Whether the open workspace is read-only: an action that writes to it is not available then. */
  readOnly: boolean;
  /** Why it is, for an action that stays listed then; `null` when it can be written to. */
  readOnlyReason: string | null;
  navigate: UseNavigateResult<string>;
  toggleTheme: () => void;
  openCreateItem: (projectId: string) => void;
  openCreateProject: () => void;
  openShortcuts: () => void;
  /** Backs the open workspace up to a file the person chooses. */
  backUpWorkspace: () => void;
  /** Restores a workspace from a backup file the person chooses. */
  restoreBackup: () => void;
  /** Exports a project or the workspace to a file the person chooses. */
  exportToFile: (target: ExportTarget) => void;
  /** Whether that export is under way. */
  isExporting: (target: ExportTarget) => boolean;
  /** Imports a CSV file the person chooses into a project. */
  importCsv: (project: ImportProject) => void;
};

/** One thing the palette can do. */
export type Action = {
  /** Unique in a registry; a feature prefixes its own (`undo`, `go-to-project:<id>`). */
  id: string;
  title: string;
  /** The heading the action is listed under. */
  group: string;
  /** Words besides the title that find the action. */
  keywords?: readonly string[];
  /**
   * The keys that run the action, shown beside it (`["Ctrl", "N"]`) and listed in the shortcuts
   * dialog. Taken from the keymap (`shortcutOf`), which is where the key is bound.
   */
  shortcut?: readonly string[];
  icon?: LucideIcon;
  /** Whether the action is offered now; an action that is not is hidden. Offered when absent. */
  isAvailable?: (context: ActionContext) => boolean;
  /** Whether what the action started is under way: it is listed and cannot be run again. */
  isBusy?: (context: ActionContext) => boolean;
  /** Why the action cannot run now: it is listed with the reason and cannot be run. */
  disabledReason?: (context: ActionContext) => string | null;
  run: (context: ActionContext) => void;
};

/** An action was registered under an ID that another action already has. */
export class DuplicateActionError extends Error {
  readonly id: string;

  constructor(id: string) {
    super(`an action with the id "${id}" is already registered`);
    this.name = "DuplicateActionError";
    this.id = id;
  }
}

export type ActionRegistry = {
  /**
   * Adds the actions and gives the function that removes exactly those. Either all of them are
   * added or, when one's ID is taken (by a registered action or by another of these), none is and
   * a `DuplicateActionError` is thrown.
   */
  register: (actions: readonly Action[]) => () => void;
  /** The registered actions in registration order; the same array until a registration changes it. */
  list: () => readonly Action[];
  subscribe: (listener: () => void) => () => void;
};

export function createRegistry(): ActionRegistry {
  let actions: readonly Action[] = [];
  const listeners = new Set<() => void>();
  const changed = () => {
    for (const listener of [...listeners]) listener();
  };

  return {
    register(added) {
      const taken = new Set(actions.map((action) => action.id));
      for (const action of added) {
        if (taken.has(action.id)) throw new DuplicateActionError(action.id);
        taken.add(action.id);
      }
      const own = new Set(added);
      actions = [...actions, ...added];
      changed();
      return () => {
        const remaining = actions.filter((action) => !own.has(action));
        if (remaining.length === actions.length) return;
        actions = remaining;
        changed();
      };
    },
    list: () => actions,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/**
 * The actions whose title or keywords hold a word that begins with each word of `text`, in their
 * order; all of them when `text` has no word. Case is ignored.
 */
export function filterActions(actions: readonly Action[], text: string): Action[] {
  const terms = wordsOf(text);
  if (terms.length === 0) return [...actions];
  return actions.filter((action) => {
    const words = wordsOf([action.title, ...(action.keywords ?? [])].join(" "));
    return terms.every((term) => words.some((word) => word.startsWith(term)));
  });
}

function wordsOf(text: string): string[] {
  return text
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter((word) => word !== "");
}
