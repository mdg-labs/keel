import type { Command_Deserialize, Executed_Serialize } from "@/lib/bindings.gen";
import type { UndoStack } from "./stack";

export type UndoDirection = "undo" | "redo";

/** What a session needs from the app: how a command is run and how its failure is shown. */
export type UndoDeps = {
  /** Runs an inverse; it must not record it as a new command. */
  replay: (command: Command_Deserialize) => Promise<Executed_Serialize>;
  /** Called when an inverse was refused or failed; its entry is already dropped. */
  failed: (direction: UndoDirection, error: unknown) => void;
  /** Called after an inverse has run, with what the core answered. */
  replayed: (executed: Executed_Serialize) => void;
  /** Whether the app is switching to another workspace; nothing is sent until it has settled. */
  switching: () => boolean;
  /** Called when a run starts; what it gives is called when the run has been answered. */
  started?: (direction: UndoDirection) => () => void;
};

/**
 * Runs undo and redo on a stack.
 *
 * One run at a time: a request that arrives while one is running, or while the app is switching
 * to another workspace (the stacks belong to the one that is left, or stay as they are when the
 * switch fails), is ignored. A command the user
 * runs while a run is on its way is recorded in the stack as usual and clears the redo stack; the
 * counter-entry of the run (the redo of an undo, the undo of a redo) then no longer fits the state
 * and is dropped instead of being put in the stack. An entry that is refused or fails is dropped.
 */
export class UndoSession {
  private running = false;

  constructor(
    readonly stack: UndoStack,
    private readonly deps: UndoDeps,
  ) {}

  get busy(): boolean {
    return this.running;
  }

  private get blocked(): boolean {
    return this.running || this.deps.switching();
  }

  /** Records what a command that was run by the user left behind to undo it. */
  record(executed: Executed_Serialize): void {
    this.stack.record(executed.command_id, executed.inverse);
  }

  /** Undoes the last command; with `only`, only when it is the one of the execution `only`. */
  undo(only?: string): Promise<void> {
    if (this.blocked || (only !== undefined && !this.stack.isNext(only))) return Promise.resolve();
    return this.run("undo", this.stack.takeUndo());
  }

  /** Redoes the last undone command. */
  redo(): Promise<void> {
    if (this.blocked) return Promise.resolve();
    return this.run("redo", this.stack.takeRedo());
  }

  private async run(
    direction: UndoDirection,
    entry: { id: string; command: Command_Deserialize } | undefined,
  ): Promise<void> {
    if (!entry) return;
    this.running = true;
    const answered = this.deps.started?.(direction);
    const generation = this.stack.generation;
    let executed: Executed_Serialize;
    try {
      executed = await this.deps.replay(entry.command);
    } catch (error) {
      this.deps.failed(direction, error);
      return;
    } finally {
      this.running = false;
      answered?.();
    }
    this.deps.replayed(executed);
    if (!executed.inverse || this.stack.generation !== generation) return;
    if (direction === "undo") this.stack.pushRedo(executed.command_id, executed.inverse);
    else this.stack.pushUndo(executed.command_id, executed.inverse);
  }
}
