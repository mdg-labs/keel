/**
 * Where a binding is handled: by the shortcut layer, which runs the registered action with the
 * binding's ID (`global`); by the list, on the row that has the focus (`list`); by the board, on the card that has the focus
 * (`board`); by the calendar, on the day that has the focus (`calendar`); by the Gantt chart, on
 * the row or the link that has the focus (`gantt`); or by something
 * else that owns the key already (`elsewhere`), which is listed here only so that no binding
 * takes it twice and so that the shortcuts dialog can name it.
 */
export type BindingScope = "global" | "list" | "board" | "calendar" | "gantt" | "elsewhere";

/** How long the first key of a sequence waits for the next. */
export const SEQUENCE_TIMEOUT_MS = 1500;

export type Binding = {
  /** The ID of the registered action that a `global` binding runs; a name of its own otherwise. */
  id: string;
  title: string;
  /** The heading the shortcuts dialog lists the binding under. */
  group: string;
  scope: BindingScope;
  /**
   * The ways to press it. A sequence is its steps with a space between them (`g l`); a step is the
   * `key` of a keyboard event (`c`, `?`, `ArrowDown`), with the modifiers before it (`ctrl+k`).
   */
  keys: readonly string[];
};

/**
 * Every shortcut of the app, the one place that says which key does what. The shortcut layer and
 * the list read their keys from here, and the actions that have a shortcut show it from here.
 */
export const KEYMAP: readonly Binding[] = [
  { id: "go-to:search", title: "Go to Search", group: "Go to", scope: "global", keys: ["/"] },
  { id: "view:list", title: "Switch to list", group: "View", scope: "global", keys: ["g l"] },
  { id: "view:board", title: "Switch to board", group: "View", scope: "global", keys: ["g b"] },
  { id: "view:calendar", title: "Switch to calendar", group: "View", scope: "global", keys: ["g c"] },
  { id: "view:gantt", title: "Switch to Gantt", group: "View", scope: "global", keys: ["g t"] },
  { id: "new-item", title: "New item", group: "Create", scope: "global", keys: ["c"] },
  { id: "shortcuts", title: "Keyboard shortcuts", group: "Help", scope: "global", keys: ["?"] },

  { id: "list:next", title: "Next row", group: "List", scope: "list", keys: ["j", "ArrowDown"] },
  {
    id: "list:previous",
    title: "Previous row",
    group: "List",
    scope: "list",
    keys: ["k", "ArrowUp"],
  },
  { id: "list:first", title: "First row", group: "List", scope: "list", keys: ["Home"] },
  { id: "list:last", title: "Last row", group: "List", scope: "list", keys: ["End"] },
  { id: "list:page-up", title: "A page up", group: "List", scope: "list", keys: ["PageUp"] },
  { id: "list:page-down", title: "A page down", group: "List", scope: "list", keys: ["PageDown"] },
  { id: "list:open", title: "Open the item", group: "List", scope: "list", keys: ["Enter"] },
  { id: "list:status", title: "Change status", group: "List", scope: "list", keys: ["s"] },
  { id: "list:priority", title: "Change priority", group: "List", scope: "list", keys: ["p"] },
  { id: "list:assignees", title: "Change assignees", group: "List", scope: "list", keys: ["a"] },
  { id: "list:due", title: "Change due date", group: "List", scope: "list", keys: ["d"] },
  { id: "list:delete", title: "Delete the item", group: "List", scope: "list", keys: ["Delete"] },

  { id: "board:next-card", title: "Next card", group: "Board", scope: "board", keys: ["j", "ArrowDown"] },
  {
    id: "board:previous-card",
    title: "Previous card",
    group: "Board",
    scope: "board",
    keys: ["k", "ArrowUp"],
  },
  {
    id: "board:previous-column",
    title: "Previous column",
    group: "Board",
    scope: "board",
    keys: ["h", "ArrowLeft"],
  },
  {
    id: "board:next-column",
    title: "Next column",
    group: "Board",
    scope: "board",
    keys: ["l", "ArrowRight"],
  },
  { id: "board:open", title: "Open the item", group: "Board", scope: "board", keys: ["Enter"] },
  {
    id: "board:move-up",
    title: "Move the card up",
    group: "Board",
    scope: "board",
    keys: ["alt+ArrowUp"],
  },
  {
    id: "board:move-down",
    title: "Move the card down",
    group: "Board",
    scope: "board",
    keys: ["alt+ArrowDown"],
  },
  {
    id: "board:move-left",
    title: "Move the card to the previous column",
    group: "Board",
    scope: "board",
    keys: ["alt+ArrowLeft"],
  },
  {
    id: "board:move-right",
    title: "Move the card to the next column",
    group: "Board",
    scope: "board",
    keys: ["alt+ArrowRight"],
  },

  {
    id: "calendar:previous-day",
    title: "Previous day",
    group: "Calendar",
    scope: "calendar",
    keys: ["h", "ArrowLeft"],
  },
  {
    id: "calendar:next-day",
    title: "Next day",
    group: "Calendar",
    scope: "calendar",
    keys: ["l", "ArrowRight"],
  },
  {
    id: "calendar:previous-week",
    title: "The same day a week earlier",
    group: "Calendar",
    scope: "calendar",
    keys: ["k", "ArrowUp"],
  },
  {
    id: "calendar:next-week",
    title: "The same day a week later",
    group: "Calendar",
    scope: "calendar",
    keys: ["j", "ArrowDown"],
  },
  {
    id: "calendar:week-start",
    title: "First day of the week",
    group: "Calendar",
    scope: "calendar",
    keys: ["Home"],
  },
  {
    id: "calendar:week-end",
    title: "Last day of the week",
    group: "Calendar",
    scope: "calendar",
    keys: ["End"],
  },
  {
    id: "calendar:previous-period",
    title: "Previous month or week",
    group: "Calendar",
    scope: "calendar",
    keys: ["PageUp"],
  },
  {
    id: "calendar:next-period",
    title: "Next month or week",
    group: "Calendar",
    scope: "calendar",
    keys: ["PageDown"],
  },
  {
    id: "calendar:open-day",
    title: "Open the day's items",
    group: "Calendar",
    scope: "calendar",
    keys: ["Enter"],
  },
  {
    id: "calendar:move-earlier",
    title: "Move the item a day earlier",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+ArrowLeft"],
  },
  {
    id: "calendar:move-later",
    title: "Move the item a day later",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+ArrowRight"],
  },
  {
    id: "calendar:move-week-earlier",
    title: "Move the item a week earlier",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+ArrowUp"],
  },
  {
    id: "calendar:move-week-later",
    title: "Move the item a week later",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+ArrowDown"],
  },
  {
    id: "calendar:due-earlier",
    title: "Move the item's due date a day earlier",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+shift+ArrowLeft"],
  },
  {
    id: "calendar:due-later",
    title: "Move the item's due date a day later",
    group: "Calendar",
    scope: "calendar",
    keys: ["alt+shift+ArrowRight"],
  },

  { id: "gantt:next-row", title: "Next row", group: "Gantt", scope: "gantt", keys: ["j", "ArrowDown"] },
  {
    id: "gantt:previous-row",
    title: "Previous row",
    group: "Gantt",
    scope: "gantt",
    keys: ["k", "ArrowUp"],
  },
  { id: "gantt:first-row", title: "First row", group: "Gantt", scope: "gantt", keys: ["Home"] },
  { id: "gantt:last-row", title: "Last row", group: "Gantt", scope: "gantt", keys: ["End"] },
  { id: "gantt:open", title: "Open the item", group: "Gantt", scope: "gantt", keys: ["Enter"] },
  {
    id: "gantt:move-earlier",
    title: "Move the bar a day earlier",
    group: "Gantt",
    scope: "gantt",
    keys: ["alt+ArrowLeft"],
  },
  {
    id: "gantt:move-later",
    title: "Move the bar a day later",
    group: "Gantt",
    scope: "gantt",
    keys: ["alt+ArrowRight"],
  },
  {
    id: "gantt:due-earlier",
    title: "Move the due date a day earlier",
    group: "Gantt",
    scope: "gantt",
    keys: ["alt+shift+ArrowLeft"],
  },
  {
    id: "gantt:due-later",
    title: "Move the due date a day later",
    group: "Gantt",
    scope: "gantt",
    keys: ["alt+shift+ArrowRight"],
  },
  {
    id: "gantt:remove-link",
    title: "Remove the selected dependency",
    group: "Gantt",
    scope: "gantt",
    keys: ["Delete"],
  },

  {
    id: "panel:close",
    title: "Close the item's panel",
    group: "Item panel",
    scope: "elsewhere",
    keys: ["Escape"],
  },
  {
    id: "panel:open-page",
    title: "Open the item as a page",
    group: "Item panel",
    scope: "elsewhere",
    keys: ["alt+Enter"],
  },
  {
    id: "palette:open-page",
    title: "Open the chosen item as a page",
    group: "Command palette",
    scope: "elsewhere",
    keys: ["shift+Enter"],
  },
  {
    id: "palette:open",
    title: "Command palette",
    group: "Everywhere",
    scope: "elsewhere",
    keys: ["ctrl+k"],
  },
  {
    id: "sidebar:toggle",
    title: "Show or hide the sidebar",
    group: "Everywhere",
    scope: "elsewhere",
    keys: ["ctrl+b"],
  },
  { id: "undo", title: "Undo", group: "Everywhere", scope: "elsewhere", keys: ["ctrl+z"] },
  {
    id: "redo",
    title: "Redo",
    group: "Everywhere",
    scope: "elsewhere",
    keys: ["ctrl+y", "ctrl+shift+Z"],
  },
];

/** The steps of one way to press a binding. */
export function stepsOf(keys: string): string[] {
  return keys.split(" ");
}

/** Two bindings that want the same keys: the same sequence, or one that begins the other. */
export type Conflict = { keys: string; other: string; ids: [string, string] };

/** Whether a binding belongs to one view, whose keys are live only while that view has the focus. */
const inView = (scope: BindingScope) =>
  scope === "list" || scope === "board" || scope === "calendar" || scope === "gantt";

/**
 * The pairs of ways to press that cannot both work: identical sequences, and a sequence that is the
 * beginning of another (`g` next to `g l` would run at the first key and never reach the second).
 * The keys of two different views may be the same, since only one of them is on screen.
 */
export function findConflicts(bindings: readonly Binding[]): Conflict[] {
  const ways = bindings.flatMap((binding) =>
    binding.keys.map((keys) => ({
      id: binding.id,
      scope: binding.scope,
      keys,
      steps: stepsOf(keys),
    })),
  );
  const conflicts: Conflict[] = [];
  for (let first = 0; first < ways.length; first += 1) {
    for (let second = first + 1; second < ways.length; second += 1) {
      const a = ways[first] as (typeof ways)[number];
      const b = ways[second] as (typeof ways)[number];
      if (a.scope !== b.scope && inView(a.scope) && inView(b.scope)) continue;
      const shared = Math.min(a.steps.length, b.steps.length);
      if (a.steps.slice(0, shared).every((step, index) => step === b.steps[index])) {
        conflicts.push({ keys: a.keys, other: b.keys, ids: [a.id, b.id] });
      }
    }
  }
  return conflicts;
}

const STEP_NAMES: Readonly<Record<string, string>> = {
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
  Escape: "Esc",
  PageUp: "PgUp",
  PageDown: "PgDn",
};

function partName(part: string): string {
  const named = STEP_NAMES[part];
  if (named) return named;
  return part.charAt(0).toUpperCase() + part.slice(1);
}

/** The keys of one step as they are shown on a shortcut hint: `ctrl+k` is `["Ctrl", "K"]`. */
export function stepLabel(step: string): string[] {
  return step.split("+").map(partName);
}

/** The keys of one way to press a binding as hints, the steps of a sequence one after the other. */
export function keysLabel(keys: string): string[] {
  return stepsOf(keys).flatMap(stepLabel);
}

/** The binding the action with this ID runs, if the keymap has one. */
export function bindingOf(id: string): Binding | undefined {
  return KEYMAP.find((binding) => binding.id === id);
}

/** The hints of the action's shortcut, to put on the action; none for an action without a binding. */
export function shortcutOf(id: string): readonly string[] | undefined {
  const keys = bindingOf(id)?.keys[0];
  return keys === undefined ? undefined : keysLabel(keys);
}
