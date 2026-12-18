import { useEffect, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { events, type Executed_Serialize, type NodeId } from "@/lib/bindings.gen";
import { ask, execute, workspaceSwitches } from "@/lib/core";
import { affects } from "@/lib/core-events";
import { useReadOnly } from "@/lib/read-only";
import { applyEdits, changedLines, remoteEdits } from "./merge";
import { isCrlfOnly, normalizeBreaks } from "./text";

/** How long typing has to pause before the text is sent. */
export const SAVE_DELAY_MS = 800;

const SWITCHED = "The workspace was switched before it was sent.";
const READ_ONLY = "The workspace is read-only.";

export type SaveState = { status: "idle" } | { status: "saving" } | { status: "failed"; message: string };

/** What the saver asks of the editor that shows the text. */
export type EditorPort = {
  /**
   * Brings the change the core made, from the text `base` to the text `remote`, into the text of
   * the editor, which may hold typing that is not saved yet. Typing is never replaced.
   */
  merge(base: string, remote: string): void;
};

/** What the editor tells the saver. */
export type EditorHost = {
  /** The editor was created with `text`. */
  attach(port: EditorPort, text: string): void;
  /** The editor was removed. */
  detach(port: EditorPort): void;
  /** The text of the editor is now `text`: typed by the user (`byUser`) or changed by `merge`. */
  edited(text: string, byUser: boolean): void;
  /** The editor lost focus. */
  blurred(): void;
};

/**
 * Sends the description of one item to the core as it is edited, and keeps track of what the core
 * holds.
 *
 * - `baseline` is the text the core is believed to hold: what the last accepted read of the item
 *   showed, or the text of a save the core has acknowledged. Nothing is sent while the text of the
 *   editor equals it (compared with every line break read as `\n`, so a text whose breaks the
 *   editor cannot show is never sent back rewritten without an edit). Whenever the editor differs
 *   from the baseline a save is pending or running.
 * - The text the saver starts with is only what the section was handed: the answer the detail panel
 *   had cached when the section was shown, which may predate changes made while the panel was
 *   closed or another item was open. The saver therefore reads the item itself when it is
 *   activated (each time the section is shown, whatever brought it: the panel opening, another item
 *   opening in it, a workspace being opened again), and sends nothing before that first read has
 *   been taken.
 * - The saver then reads the item each time `core-changed` says it may have changed, and numbers
 *   its reads in the order it issues them. `epoch` counts the saver's own sends and answers (it
 *   moves when a save starts and when it ends), and every read remembers the epoch it was issued
 *   in. A read that is delivered in the epoch it was issued in cannot have been overtaken by one of
 *   the saver's writes, and is taken as the core's text: it is dropped only when a read issued
 *   later has been taken already (reads are applied in the order they were issued).
 * - The version of the document is only compared for equality (it is opaque). `baselineVersion` is
 *   the version at which the core held `baseline`: that of the last read that was taken outside a
 *   save, of the read that moved the baseline, or the version the save's answer carries. A read
 *   that is delivered in a later epoch may show the core from before a save: when its version is
 *   `baselineVersion` it shows exactly the state the saver holds and nothing changes, and
 *   otherwise it is not used and the saver reads again at once, in the epoch it is in; that read
 *   is the core's text.
 * - While a save runs, a read cannot be told from the save's own echo or from the state before the
 *   save by its text: someone else may have written the same text, or written it back. Such a read,
 *   one that shows the baseline or the text being sent, changes nothing when it is taken; the saver
 *   notes its version. So does a read that moves the baseline without being taken for a change on
 *   top of the save: its version does not say whether it came before the save's commit or after
 *   it. When the save is acknowledged, a noted version is understood when it is the one the save
 *   answered with (the echo), the one the save started from (no change at all), or the one the
 *   baseline then has; for any other, the saver reads the item once more after the
 *   acknowledgement. That read is issued after the save and is the core's text: when its version is
 *   the save's, the core holds exactly the text of the save and that is the baseline; when it shows
 *   more than the saver holds, the change is merged into the editor and becomes the baseline. When reads
 *   taken during the save had moved the baseline, that read is merged against the last of them, the
 *   text the editor was brought up to, and not against the text of the save. A save's own change of
 *   the core always raises `core-changed`, so a read follows every save as well.
 * - A save is sent only while no read is out. A save that is asked for while one is (typing
 *   pause, blur, the panel closing, the next save of a queue) waits for it: the whole text is sent,
 *   so it has to be built on the core's text, and a change that the read shows is merged into the
 *   editor first (see below), also when the editor is gone by then. Every way a read can end lets
 *   the waiting save go on: it is taken, it equals the baseline, it is not used and the saver reads
 *   again (that read is then waited for), it is overtaken by a newer one that was taken, it is
 *   answered after the workspace was switched (the save then finds that, and offers the text), and
 *   it is answered after the section went away. When the reads a save is waiting for fail or find
 *   no item, the text is kept, the failure is shown with a retry (a toast when the section is
 *   gone), and nothing is sent: the item has to be read again first, which the retry and the next
 *   text typed do. A read that fails while no save waits for it shows nothing (the detail panel
 *   asks the core for the same item and shows its failure), but it leaves the text of the core
 *   unknown too: the next save reads the item again and merges what it shows before it sends.
 * - A taken read that equals the baseline changes nothing, and neither does one that equals the
 *   text of the save that is running while no read has shown the save applied (see above). Any
 *   other taken read is a change by someone else and is merged into the editor (see `remoteEdits`),
 *   also while a save runs; when the editor is gone the same merge is made on the text that was
 *   typed. While a save runs, the core may or may not have applied it when a read is answered, so
 *   such a read is merged against the text it is closer to by lines (`changedLines`), the baseline
 *   or the text being sent (the baseline when it is as close to both): a read that is the text
 *   being sent with someone else's change on top of it is then not merged against the text from
 *   before the save, which would bring the saved lines in twice. Once a read has shown the core
 *   with the save applied (a change on top of it), every read taken after that during the same save
 *   is merged against the one before it, however near it is to the text being sent. When the save
 *   is acknowledged the baseline is the last read taken that way, or else the text of the save,
 *   since the core holds exactly that then, unless a read during the save moved the baseline
 *   without being placed by its version: the baseline then stays the last text a read moved it to
 *   and the read that follows the acknowledgement decides (see above). Anything of someone
 *   else's that the editor took over meanwhile is saved with the next save.
 * - The text is sent after typing pauses, when the editor loses focus, when the panel goes away
 *   and when the window is hidden for good. One command runs at a time: what is typed while it
 *   runs is sent after it.
 * - While the workspace is read-only nothing is sent, whatever asks for it, and a save that runs when
 *   it turns read-only is the last one: text typed while it ran is not sent after it. A text typed
 *   before the workspace became read-only, or while a save ran, is kept, and offered to the user in
 *   a toast when the section goes away; it is sent again once the workspace is writable.
 * - A refused or failed command keeps the text, reports its message and sends nothing more until
 *   the text changes or the user retries. A save that was asked for while it ran goes on when the
 *   text is no longer the refused one.
 * - A text that is still unsent when the section goes away is sent for the item it belongs to.
 *   When that cannot be done (the command fails, or the workspace was switched meanwhile and the
 *   item is not in the one that is open) the text is offered to the user in a toast.
 */
export class DescriptionSaver {
  private baseline: string;
  /** The version of the document at which the core held `baseline`; `null` until a read has been taken. */
  private baselineVersion: string | null = null;
  private current: string | null = null;
  private port: EditorPort | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running = false;
  private again = false;
  private failed: { text: string; message: string } | null = null;
  private offered: string | null = null;
  private mounted = true;
  private shown: SaveState = { status: "idle" };
  private readonly switches = workspaceSwitches();
  /** The text of the save that is running. */
  private sending: string | null = null;
  /** The text a read showed that was taken for the text of the save that is running with changes on top. */
  private after: string | null = null;
  /** The version of the read that showed `after`. */
  private afterVersion: string | null = null;
  /** The text and the version of the last save that was acknowledged: the core held exactly that at that version. */
  private saved: { text: string; version: string } | null = null;
  /** The versions of the reads taken while a save runs that were not placed by their version: the baseline, the text being sent, or a change that moved the baseline. */
  private unplaced: string[] = [];
  /** Whether a read taken while the save runs moved the baseline to a text of someone else's. */
  private moved = false;
  /** Moves when a save starts and when it ends. */
  private epoch = 0;
  /** The number of reads issued, and the number of the newest one that was taken. */
  private issued = 0;
  private taken = 0;
  private listening: Promise<() => void> | null = null;
  /**
   * Whether the text of the core is known well enough to send: the first read of this activation
   * has been taken, and no read that a save waited for has failed since. Nothing is sent otherwise.
   */
  private ready = false;
  /** The number of the newest read that failed or found no item: reads up to it do not make the text known. */
  private unknownFrom = 0;
  /** A save was asked for while a read was out, or before the text of the core was known. */
  private flushWanted = false;
  /** The reads that have been issued and not answered. */
  private reading = 0;
  /** Whether the workspace is read-only: nothing is sent while it is. */
  private readOnly = false;

  constructor(
    private readonly itemId: NodeId,
    private readonly itemKey: string,
    initial: string,
    private readonly onState: (state: SaveState) => void,
    private readonly delay = SAVE_DELAY_MS,
  ) {
    this.baseline = initial;
  }

  /** The workspace became read-only, or writable again. */
  setReadOnly(readOnly: boolean) {
    if (this.readOnly === readOnly) return;
    this.readOnly = readOnly;
    if (!readOnly) this.evaluate();
  }

  /** The text of the core as far as the saver knows; what a new editor starts with. */
  held(): string {
    return this.baseline;
  }

  attach(port: EditorPort, text: string) {
    this.port = port;
    this.current = text;
    // The core's text may have changed between the render that created the editor and now.
    if (text !== this.baseline) port.merge(text, this.baseline);
    this.evaluate();
  }

  detach(port: EditorPort) {
    if (this.port === port) this.port = null;
  }

  edited(text: string, byUser: boolean) {
    this.current = text;
    if (byUser) {
      this.failed = null;
      this.state({ status: "idle" });
    }
    this.evaluate();
  }

  /** Reads the item; `deliver` handles what it shows. */
  private read() {
    const number = ++this.issued;
    const epoch = this.epoch;
    const switches = workspaceSwitches();
    this.reading += 1;
    ask({ type: "get_item", id: this.itemId, include_deleted: false }, "item").then(
      (detail) => {
        this.reading -= 1;
        if (switches !== workspaceSwitches()) {
          // The item is not in the workspace that is open now; a save asked for says so.
          this.ready = true;
          this.release();
        } else if (!detail) {
          this.unreadable(number, "The item was not found.");
        } else if (this.mounted || this.flushWanted || this.running || !this.ready) {
          this.deliver(detail.description, detail.version, number, epoch);
        }
      },
      (error: unknown) => {
        this.reading -= 1;
        this.unreadable(number, error instanceof Error ? error.message : String(error));
      },
    );
  }

  /**
   * A read gave no text, so what the core holds is not known any more: the item has to be read
   * again before anything is sent. It matters at once when a save waits for it and no other read
   * is out: the text is kept and the failure shown.
   */
  private unreadable(number: number, reason: string) {
    if (number < this.taken) {
      this.release();
      return;
    }
    this.unknownFrom = Math.max(this.unknownFrom, number);
    this.ready = false;
    if (!this.flushWanted || this.reading > 0) return;
    this.flushWanted = false;
    const message = `The description could not be read before it was saved: ${reason}`;
    this.failed = { text: this.current ?? "", message };
    this.state({ status: "failed", message });
    if (!this.mounted) this.offer(message);
  }

  private deliver(value: string, version: string, number: number, epoch: number) {
    if (number < this.taken) {
      this.release();
      return;
    }
    if (epoch !== this.epoch) {
      if (version !== this.baselineVersion) this.read();
      else this.release();
      return;
    }
    this.taken = number;
    if (number > this.unknownFrom) this.ready = true;
    if (this.sending === null && this.saved?.version === version) {
      // The core is exactly at the commit of the last save, whatever the baseline was taken to be.
      this.baseline = this.saved.text;
      this.baselineVersion = version;
      this.release();
      return;
    }
    if (this.sending === null) {
      this.baselineVersion = version;
    } else if (value === this.baseline || value === this.sending) {
      this.unplaced.push(version);
    }
    if (this.sending !== null && this.after === null && value === this.sending) {
      // The save's own write or someone else's write of the same text: the version the save
      // answers with tells which, so nothing is taken from this read until then.
    } else if (value !== this.baseline) {
      // Once a read has shown the core with the save applied (`after`), the core stays ahead of it:
      // every later read is built on that one, the baseline.
      const onSave =
        this.after === null &&
        this.sending !== null &&
        changedLines(this.sending, value) < changedLines(this.baseline, value);
      const previous = onSave ? (this.sending as string) : this.baseline;
      // A read that moved the baseline and was not taken for a change on top of the save is not
      // placed by its version either, before the save's commit or after it.
      if (this.sending !== null && this.after === null && !onSave) this.unplaced.push(version);
      this.baseline = value;
      this.baselineVersion = version;
      this.moved = true;
      this.after = onSave || this.after !== null ? value : null;
      this.afterVersion = this.after === null ? null : version;
      if (this.port) this.port.merge(previous, value);
      else if (this.current !== null) this.current = this.mergeText(previous, value, this.current);
    }
    this.release();
  }

  /** The merge of a change of the core into typed text when there is no editor to make it in. */
  private mergeText(base: string, remote: string, typed: string): string {
    const local = normalizeBreaks(typed);
    const merged = applyEdits(local, remoteEdits(normalizeBreaks(base), local, normalizeBreaks(remote)));
    return isCrlfOnly(typed) ? merged.replaceAll("\n", "\r\n") : merged;
  }

  /** Nothing is held back any more: sends what was asked for, or looks at what is typed. */
  private release() {
    if (this.flushWanted) {
      this.flushWanted = false;
      void this.flush();
    } else {
      this.evaluate();
    }
  }

  blurred() {
    void this.flush();
  }

  retry() {
    this.failed = null;
    this.state({ status: "idle" });
    void this.flush();
  }

  /** The section is shown again (React runs effects twice in development). */
  activate() {
    this.mounted = true;
    window.addEventListener("pagehide", this.hide);
    this.listening = events.coreChanged.listen((event) => {
      if (affects(event.payload, "get_item")) this.read();
    });
    this.listening.catch((error: unknown) => {
      console.error("Keel: cannot listen for core-changed", error);
    });
    this.read();
  }

  /** The section goes away: what is unsent is sent, or offered to the user. */
  deactivate() {
    this.mounted = false;
    window.removeEventListener("pagehide", this.hide);
    void this.listening?.then(
      (stop) => stop(),
      () => {},
    );
    this.listening = null;
    if (!this.dirty()) return;
    if (this.readOnly) {
      this.offer(READ_ONLY);
      return;
    }
    if (this.failed?.text === this.current) {
      this.offer(this.failed.message);
      return;
    }
    if (this.switches !== workspaceSwitches()) {
      this.offer(SWITCHED);
      return;
    }
    void this.flush();
  }

  private readonly hide = () => {
    void this.flush();
  };

  private dirty(): boolean {
    return this.current !== null && normalizeBreaks(this.current) !== normalizeBreaks(this.baseline);
  }

  private evaluate() {
    if (this.dirty()) this.schedule();
    else this.cancel();
  }

  private schedule() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.flush(), this.delay);
  }

  private cancel() {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  private async flush() {
    this.cancel();
    if (this.readOnly) return;
    if (this.running) {
      this.again = true;
      return;
    }
    this.running = true;
    try {
      for (;;) {
        this.again = false;
        // The workspace may have turned read-only while the last save ran: what was typed since
        // stays dirty, not marked as failed, and is sent when `setReadOnly(false)` looks at it
        // (`deactivate` has offered it by then when the section went away).
        if (this.readOnly) return;
        const text = this.current;
        if (text === null || !this.dirty() || text === this.failed?.text) return;
        if (this.waitForRead()) return;
        if (this.switches !== workspaceSwitches()) {
          this.offer(SWITCHED);
          return;
        }
        this.state({ status: "saving" });
        this.sending = text;
        this.saved = null;
        this.unplaced = [];
        this.moved = false;
        const startedAt = this.baselineVersion;
        this.epoch += 1;
        let executed: Executed_Serialize;
        try {
          executed = await execute({ type: "set_description", id: this.itemId, text });
        } catch (error) {
          this.sending = null;
          this.after = null;
          this.afterVersion = null;
          this.unplaced = [];
          this.moved = false;
          this.epoch += 1;
          const message = error instanceof Error ? error.message : String(error);
          this.failed = { text, message };
          this.state({ status: "failed", message });
          // A save asked for while this one ran is for text that is not the refused text.
          if (this.again && this.current !== text) continue;
          if (!this.mounted) this.offer(message);
          return;
        }
        this.sending = null;
        this.epoch += 1;
        this.saved = { text, version: executed.version };
        const heldAt = this.after === null ? executed.version : this.afterVersion;
        const unsure = this.unplaced.some(
          (version) => version !== executed.version && version !== heldAt && version !== startedAt,
        );
        // When a read that is not understood follows, the editor has been brought up to the last text
        // a read moved the baseline to, and the read is merged against that one.
        const keep = unsure && this.moved && this.after === null;
        if (!keep) {
          this.baseline = this.after ?? text;
          this.baselineVersion = heldAt;
        }
        this.after = null;
        this.afterVersion = null;
        this.unplaced = [];
        this.moved = false;
        // A read that showed the baseline or the text sent, at a version the answer does not account
        // for, may have been someone else's write that landed after the save: only a read issued
        // now shows what the core holds.
        if (unsure) this.read();
        this.failed = null;
        this.state({ status: "idle" });
        if (!this.again) {
          this.evaluate();
          return;
        }
      }
    } finally {
      this.running = false;
    }
  }

  /**
   * Holds the save back while the text of the core is not known or a read of it is out: `release`
   * goes on with it once the read has ended. Reads the item itself when none is out.
   */
  private waitForRead(): boolean {
    if (this.ready && this.reading === 0) return false;
    this.flushWanted = true;
    if (this.reading === 0) this.read();
    return true;
  }

  private state(state: SaveState) {
    const same =
      state.status === this.shown.status &&
      (state.status !== "failed" || (this.shown.status === "failed" && state.message === this.shown.message));
    if (same || !this.mounted) return;
    this.shown = state;
    this.onState(state);
  }

  private offer(reason: string) {
    const text = this.current ?? "";
    if (text === this.offered) return;
    this.offered = text;
    toastManager.add({
      type: "error",
      title: `The description of ${this.itemKey} was not saved`,
      description: reason,
      actionProps: {
        children: "Copy text",
        onClick: () => void navigator.clipboard.writeText(text),
      },
    });
  }
}

/**
 * The saver of the description of `itemId` for the lifetime of the calling section, and its
 * state. `initial` is the description the item had when the section was shown.
 */
export function useDescriptionSaver(itemId: NodeId, itemKey: string, initial: string, delay = SAVE_DELAY_MS) {
  const [state, setState] = useState<SaveState>({ status: "idle" });
  const [saver] = useState(() => new DescriptionSaver(itemId, itemKey, initial, setState, delay));
  const readOnly = useReadOnly();

  useEffect(() => {
    saver.setReadOnly(readOnly);
  }, [saver, readOnly]);

  useEffect(() => {
    saver.activate();
    return () => saver.deactivate();
  }, [saver]);

  return { saver, state };
}
