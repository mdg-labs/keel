import { useEffect, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { events, type Executed_Serialize, type NodeId } from "@/lib/bindings.gen";
import {
  ask,
  closeOutcomeUnknown,
  type CoreError,
  execute,
  isOutcomeUnknown,
  workspaceSwitches,
} from "@/lib/core";
import { affects } from "@/lib/core-events";
import { useReadOnly } from "@/lib/read-only";
import { normalizeBreaks } from "./text";

/** How long typing has to pause before the text is sent. */
export const SAVE_DELAY_MS = 800;

const SWITCHED = "The workspace was switched before it was sent.";
const READ_ONLY = "The workspace is read-only.";

export type SaveState =
  | { status: "idle" }
  | { status: "saving" }
  /** `unknown`: it cannot be told whether the save was made. */
  | { status: "failed"; message: string; unknown: boolean };

/** What the saver asks of the editor that shows the text. */
export type EditorPort = {
  /**
   * Makes the editor hold `text`, as the core has it: only the part between the common beginning
   * and the common end of the two texts is replaced, and the replacement is no undo step. The
   * saver asks this only of an editor that is not being edited.
   */
  show(text: string): void;
};

/** What the editor tells the saver. */
export type EditorHost = {
  /** The editor was created with `text`; it does not have focus. */
  attach(port: EditorPort, text: string): void;
  /** The editor was removed. */
  detach(port: EditorPort): void;
  /** The text of the editor is now `text`: typed by the user (`byUser`) or set by `show`. */
  edited(text: string, byUser: boolean): void;
  /** The editor got focus. */
  focused(): void;
  /** The editor lost focus. */
  blurred(): void;
};

/**
 * Sends the description of one item to the core as it is edited, and shows in the editor what the
 * core holds while it is not being edited. The two texts are never merged.
 *
 * - The editor is being edited while it has focus, whether or not anything was typed, while a save
 *   is with the core, or while it holds typed text that is not saved: waiting for the typing pause,
 *   held back, or refused. Its text then stays exactly as it is, and that text is what is saved. A
 *   change by someone else is not shown meanwhile, and the next save of typed text replaces it
 *   whole.
 * - While the editor is not being edited it takes the newest text of the core over whole, and
 *   nothing is sent for it. A text that differs only in its line breaks is not taken over.
 * - `common` is the last text the editor and the core had in common: what the editor was created
 *   with, took over, or had saved. A text of the editor that differs from it is unsaved (compared
 *   with every line break read as `\n`, so a text whose breaks the editor cannot show is never sent
 *   back rewritten without an edit). A read does not move it.
 * - `latest` is the newest text of the core the saver knows: that of the last read it took, or of
 *   the last save that was acknowledged. It is what the editor takes over once editing ends.
 * - The text the saver starts with is only what the section was handed: the answer the detail panel
 *   had cached when the section was shown, which may predate changes made while the panel was
 *   closed or another item was open. The saver therefore reads the item itself when it is
 *   activated (each time the section is shown, whatever brought it: the panel opening, another item
 *   opening in it, a workspace being opened again), and sends nothing before that first read has
 *   been taken.
 * - The saver then reads the item each time `core-changed` says it may have changed, and numbers
 *   its reads in the order it issues them; a read is dropped when a read issued later has been
 *   taken already. `epoch` moves when a save starts and when it ends, and every read remembers the
 *   epoch it was issued in.
 * - The version of the document is only compared for equality (it is opaque). No text is taken from
 *   a read that is delivered while a save runs: it may show the core from before the save or after
 *   it. When the save is acknowledged, its text is `common` and `latest`, at the version the answer
 *   carries, and whatever was read before is forgotten; if a read delivered during the save had
 *   another version, the item is read once more. The same holds for a read that was issued before
 *   the save ended and is delivered after it: at another version it is not used and the item is
 *   read again. A save that fails reads once more in the same case. A save's own change of the core
 *   always raises `core-changed`, so a read follows every save as well.
 * - A save is sent only while no read is out. A save that is asked for while one is (typing pause,
 *   blur, the panel closing, the next save of a queue) waits for it, so that an item that is gone
 *   or a workspace that was switched is found before anything is written; what is sent is the text
 *   of the editor whatever the read shows. Every way a read can end lets the waiting save go on: it
 *   is taken, it is not used and the saver reads again (that read is then waited for), it is
 *   overtaken by a newer one that was taken, it is answered after the workspace was switched (the
 *   save then finds that, and offers the text), and it is answered after the section went away.
 *   When the reads a save is waiting for fail or find no item, the text is kept, the failure is
 *   shown with a retry (a toast when the section is gone), and nothing is sent: the item has to be
 *   read again first, which the retry and the next text typed do. A read that fails while no save
 *   waits for it shows nothing (the detail panel asks the core for the same item and shows its
 *   failure), but it leaves the text of the core unknown too: the next save reads the item again
 *   before it sends.
 * - The text is sent after typing pauses, when the editor loses focus, when the panel goes away
 *   and when the window is hidden for good. One command runs at a time: what is typed while it
 *   runs is sent after it.
 * - While the workspace is read-only nothing is sent, whatever asks for it, and a save that runs when
 *   it turns read-only is the last one: text typed while it ran is not sent after it. A text typed
 *   before the workspace became read-only, or while a save ran, is kept, and offered to the user in
 *   a toast when the section goes away; it is sent again once the workspace is writable.
 * - A refused or failed command keeps the text, reports its message and sends nothing more until
 *   the text changes or the user retries. A save that was asked for while it ran goes on when the
 *   text is no longer the refused one. A save whose outcome is not known is kept the same way and
 *   said as that, never as one that was not made; a retry writes the same text again.
 * - A text that is still unsent when the section goes away is sent for the item it belongs to.
 *   When that cannot be done (the command fails, or the workspace was switched meanwhile and the
 *   item is not in the one that is open) the text is offered to the user in a toast, which stays
 *   until it is dismissed. While a save is with the core nothing is offered: that is done once it
 *   has ended, by how it ended. Where it cannot be told whether the text was saved, the toast says
 *   that and takes the place of the one `execute` shows, which does not name the item.
 */
export class DescriptionSaver {
  private common: string;
  private latest: string;
  /** The version of the document at which the core held `latest`; `null` until a read has been taken. */
  private latestVersion: string | null = null;
  private current: string | null = null;
  private port: EditorPort | null = null;
  private focus = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running = false;
  private again = false;
  private failed: { text: string; message: string } | null = null;
  /**
   * The latest text whose save has an unknown outcome, until a save is acknowledged. Unlike
   * `failed` it outlives further typing: the same text typed again is still not known to be unsaved.
   */
  private doubt: { text: string; error: CoreError } | null = null;
  private offered: string | null = null;
  private mounted = true;
  private shown: SaveState = { status: "idle" };
  private readonly switches = workspaceSwitches();
  /** Whether a save is with the core. */
  private sending = false;
  /** The versions of the reads delivered while that save is with the core. */
  private passed: string[] = [];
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
    this.common = initial;
    this.latest = initial;
  }

  /** The workspace became read-only, or writable again. */
  setReadOnly(readOnly: boolean) {
    if (this.readOnly === readOnly) return;
    this.readOnly = readOnly;
    if (!readOnly) this.evaluate();
  }

  /** The text of the core as far as the saver knows; what a new editor starts with. */
  held(): string {
    return this.latest;
  }

  attach(port: EditorPort, text: string) {
    this.port = port;
    this.focus = false;
    this.current = text;
    this.common = text;
    // The core's text may have changed between the render that created the editor and now.
    this.takeOver();
    this.evaluate();
  }

  detach(port: EditorPort) {
    if (this.port !== port) return;
    this.port = null;
    this.focus = false;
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
    this.state({ status: "failed", message, unknown: false });
    if (!this.mounted) this.offer(message);
  }

  private deliver(value: string, version: string, number: number, epoch: number) {
    if (number < this.taken) {
      this.release();
      return;
    }
    if (epoch !== this.epoch) {
      if (version !== this.latestVersion) this.read();
      else this.release();
      return;
    }
    this.taken = number;
    if (number > this.unknownFrom) this.ready = true;
    if (this.sending) {
      this.passed.push(version);
    } else {
      this.latest = value;
      this.latestVersion = version;
    }
    this.release();
  }

  /**
   * An editor that is not being edited takes the newest text of the core over. `show` reports the
   * text the editor then holds through `edited`, so this is not called from there: the editor
   * cannot be changed from within its own report of a change.
   */
  private takeOver() {
    if (!this.port || this.focus || this.sending || this.dirty()) return;
    if (normalizeBreaks(this.latest) === normalizeBreaks(this.common)) return;
    this.common = this.latest;
    this.port.show(this.latest);
  }

  /** Nothing is held back any more: sends what was asked for, or looks at what is typed. */
  private release() {
    this.takeOver();
    if (this.flushWanted) {
      this.flushWanted = false;
      void this.flush();
    } else {
      this.evaluate();
    }
  }

  focused() {
    this.focus = true;
  }

  blurred() {
    this.focus = false;
    this.takeOver();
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
    // A save that is with the core has not failed yet: `flush` offers what it leaves unsaved.
    if (this.sending || !this.dirty()) return;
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
    return this.current !== null && normalizeBreaks(this.current) !== normalizeBreaks(this.common);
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
        // stays dirty, not marked as failed, and is sent when `setReadOnly(false)` looks at it.
        // After the section has gone nothing looks at it again, so it is offered here.
        if (this.readOnly) {
          if (!this.mounted && this.dirty()) this.offer(READ_ONLY);
          return;
        }
        const text = this.current;
        if (text === null || !this.dirty() || text === this.failed?.text) return;
        if (this.waitForRead()) return;
        if (this.switches !== workspaceSwitches()) {
          this.offer(SWITCHED);
          return;
        }
        this.state({ status: "saving" });
        this.sending = true;
        this.passed = [];
        this.epoch += 1;
        let executed: Executed_Serialize;
        try {
          executed = await execute({ type: "set_description", id: this.itemId, text });
        } catch (error) {
          this.sending = false;
          this.epoch += 1;
          const message = error instanceof Error ? error.message : String(error);
          if (isOutcomeUnknown(error)) this.doubt = { text, error };
          this.failed = { text, message };
          this.state({ status: "failed", message, unknown: isOutcomeUnknown(error) });
          // What was typed may have been taken back while the save ran.
          this.takeOver();
          if (this.passed.some((version) => version !== this.latestVersion)) this.read();
          // A save asked for while this one ran, or the section going away meanwhile, is for text
          // that is not the refused text.
          if ((this.again || !this.mounted) && this.dirty() && this.current !== text) continue;
          // A text taken back to the stored one is unsent only while an unknown save leaves open
          // what is stored.
          if (!this.mounted && (this.dirty() || this.doubt)) this.offer(message);
          return;
        }
        this.sending = false;
        this.epoch += 1;
        this.common = text;
        this.latest = text;
        this.latestVersion = executed.version;
        // A read at another version may show someone else's write that landed after the save:
        // only a read issued now tells what the core holds.
        if (this.passed.some((version) => version !== executed.version)) this.read();
        this.failed = null;
        this.doubt = null;
        this.state({ status: "idle" });
        if (!this.again && this.mounted) {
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
    // A text typed back to the stored one after an unknown save may or may not be what is stored.
    const doubt = this.doubt && (this.doubt.text === text || !this.dirty()) ? this.doubt.error : null;
    if (doubt) closeOutcomeUnknown(doubt);
    // A toast has one action: once the text is copied, it is the one that dismisses.
    const dismiss = { children: "Dismiss", onClick: () => toastManager.close(id) };
    const copy = () =>
      void navigator.clipboard.writeText(text).then(
        () => toastManager.update(id, { actionProps: dismiss }),
        (error: unknown) => console.error("Keel: cannot copy the text", error),
      );
    const id: string = toastManager.add({
      type: "error",
      title: doubt
        ? `It is not known whether the description of ${this.itemKey} was saved`
        : `The description of ${this.itemKey} was not saved`,
      description: reason,
      timeout: 0,
      actionProps: text ? { children: "Copy text", onClick: copy } : dismiss,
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
