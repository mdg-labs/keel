import type { ComponentType } from "react";

/**
 * How an open editor takes an external change (the `core-changed` refresh):
 * - `replace`: the simplest integration, the whole text is set again.
 * - `preserve`: the integration that tries to keep the caret and the undo history.
 */
export type RefreshMode = "replace" | "preserve";

export interface EditorHandle {
  /** The text that would be saved through `SetDescription` right now. */
  getText(): string;
  focus(): void;
  /** Puts the caret right after the first occurrence of `needle` in the editable text. */
  placeCaretAfter(needle: string): void;
  /** Up to 12 characters of editable text before and after the caret, and whether the editor has focus. */
  caret(): { before: string; after: string; focused: boolean };
}

export interface CandidateProps {
  /** The description as the core holds it. A new value is an external change. */
  value: string;
  refreshMode: RefreshMode;
  /** Called with the new text for every user edit, never for an external refresh. */
  onChange: (text: string) => void;
  onReady: (handle: EditorHandle) => void;
}

export interface Candidate {
  name: "tiptap" | "codemirror" | "textarea";
  Component: ComponentType<CandidateProps>;
  /** Headless load, then save, with no edit. Runs in the page on a detached element. */
  roundTrip(text: string): string;
  /** Same as roundTrip, with the integration that detects the line ending of the text (when the candidate has one). */
  roundTripEolAware?(text: string): string;
  /** Headless load, one inserted "X" right after the first occurrence of `after`, then save. */
  editOnce(text: string, after: string): string;
}
