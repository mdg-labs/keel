import type { Command_Deserialize } from "@/lib/bindings.gen";

/** How many commands can be undone, and how many redone. The oldest entry is dropped past it. */
export const UNDO_LIMIT = 100;

/**
 * What undoes (or redoes) one command: the command the core handed back for it, and the ID of the
 * execution that made it (`Executed.command_id`), which a toast uses to name the command it offers
 * to undo.
 */
export type UndoEntry = { id: string; command: Command_Deserialize };

/**
 * The undo and the redo stack of one session. In memory only, bounded, and about one workspace:
 * `clear` empties both when the workspace changes.
 *
 * `generation` counts what makes the entries of a run that is on its way stale: a new user command
 * (it clears the redo stack) and a `clear`. A run reads it before it starts and gives its own
 * counter-entry back to the stack only when it has not moved.
 */
export class UndoStack {
  private undoEntries: UndoEntry[] = [];
  private redoEntries: UndoEntry[] = [];
  private moved = 0;
  private readonly listeners = new Set<() => void>();

  constructor(private readonly limit = UNDO_LIMIT) {}

  get generation(): number {
    return this.moved;
  }

  get canUndo(): boolean {
    return this.undoEntries.length > 0;
  }

  get canRedo(): boolean {
    return this.redoEntries.length > 0;
  }

  /** Whether the next undo is the one of the execution `id`. */
  isNext(id: string): boolean {
    return this.undoEntries.at(-1)?.id === id;
  }

  /**
   * Records the inverse of a command the user ran. A command without an inverse is not recorded
   * and changes nothing, the redo stack included; any other clears the redo stack. Gives whether
   * it was recorded.
   */
  record(id: string, inverse: Command_Deserialize | null | undefined): boolean {
    if (!inverse) return false;
    this.push(this.undoEntries, { id, command: inverse });
    this.redoEntries = [];
    this.moved += 1;
    this.changed();
    return true;
  }

  /** Removes and gives the entry the next undo runs. */
  takeUndo(): UndoEntry | undefined {
    const entry = this.undoEntries.pop();
    if (entry) this.changed();
    return entry;
  }

  /** Removes and gives the entry the next redo runs. */
  takeRedo(): UndoEntry | undefined {
    const entry = this.redoEntries.pop();
    if (entry) this.changed();
    return entry;
  }

  /** Keeps the inverse of an undo as the next redo. It does not count as a new command. */
  pushRedo(id: string, command: Command_Deserialize): void {
    this.push(this.redoEntries, { id, command });
    this.changed();
  }

  /** Keeps the inverse of a redo as the next undo. It does not count as a new command. */
  pushUndo(id: string, command: Command_Deserialize): void {
    this.push(this.undoEntries, { id, command });
    this.changed();
  }

  /** Forgets everything; a run that is on its way no longer gives its entry back. */
  clear(): void {
    this.undoEntries = [];
    this.redoEntries = [];
    this.moved += 1;
    this.changed();
  }

  /** Calls `listener` after every change of the stacks, until the returned function is called. */
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private push(entries: UndoEntry[], entry: UndoEntry): void {
    entries.push(entry);
    if (entries.length > this.limit) entries.splice(0, entries.length - this.limit);
  }

  private changed(): void {
    for (const listener of this.listeners) listener();
  }
}
