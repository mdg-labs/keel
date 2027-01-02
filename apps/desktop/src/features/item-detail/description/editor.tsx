import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { Annotation, Compartment, EditorState, Transaction } from "@codemirror/state";
import { drawSelection, EditorView, keymap, placeholder } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { type Ref, useEffect, useImperativeHandle, useRef } from "react";
import { isCrlfOnly, normalizeBreaks, PLACEHOLDER } from "./text";
import type { EditorHost, EditorPort } from "./use-save";

// Every colour is a theme token, so toggling `.dark` on <html> restyles the editor without a remount.
// The text is Body size (14 px, 22 px line height, docs/design.md section 3) in the app's sans-serif;
// the selection is the brand's subtle surface and the cursor the brand's text colour.
const highlight = HighlightStyle.define([
  { tag: tags.heading, fontWeight: "600", color: "var(--foreground)" },
  { tag: tags.strong, fontWeight: "600" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: [tags.link, tags.url], color: "var(--brand-text)" },
  { tag: tags.monospace, fontFamily: "var(--font-mono)", color: "var(--foreground)" },
  { tag: [tags.processingInstruction, tags.contentSeparator, tags.quote], color: "var(--muted-foreground)" },
]);

const theme = EditorView.theme({
  "&": { color: "var(--foreground)", backgroundColor: "transparent", fontSize: "0.875rem", maxHeight: "28rem" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-sans)", lineHeight: "1.375rem", minHeight: "7rem", overflow: "auto" },
  ".cm-content": { padding: "0.5rem 0.75rem", caretColor: "var(--brand-text)" },
  ".cm-placeholder": { color: "var(--muted-foreground)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--brand-text)" },
  ".cm-selectionBackground": { background: "var(--brand-subtle)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": { background: "var(--brand-subtle)" },
});

/** Marks a transaction that brings in a change of the core, which is not an edit of the user. */
const remoteChange = Annotation.define<boolean>();

/** The state refuses every edit, the text stays focusable and selectable, and says it is read-only. */
const writability = (readOnly: boolean) =>
  readOnly
    ? [EditorState.readOnly.of(true), EditorView.contentAttributes.of({ "aria-readonly": "true" })]
    : [];

/** What the section asks of the editor it shows. */
export type EditorHandle = {
  /** Focuses the editor, with the caret at `caret` of the text when that is given. */
  focus(caret?: number): void;
};

/**
 * The Markdown source of an item's description in CodeMirror 6: the text is shown as it is stored,
 * with syntax highlighting, and nothing is rendered, so nothing in it is ever executed or followed.
 * The section keeps it mounted and hidden while the description is not being edited.
 *
 * The line breaks of the text are kept: a text whose every break is `\r\n` is edited with that
 * separator and read back with `sliceDoc`, so untouched lines keep their breaks, and pasted or
 * dropped text has every break read as `\r\n`. Any other text
 * uses CodeMirror's default, which reads `\r\n`, `\r` and `\n` as breaks and writes `\n`; a text
 * with mixed breaks therefore comes back with `\n` everywhere, but only once it has been edited
 * (the saver does not send a text that differs only by its breaks).
 */
export function DescriptionEditor({
  initial,
  host,
  invalid,
  readOnly = false,
  handle,
}: {
  handle?: Ref<EditorHandle>;
  /** The text the editor starts with; later changes of the core go through `host`. */
  initial: string;
  host: EditorHost;
  /** The last save was refused: marks the text box as invalid. */
  invalid: boolean;
  /** The text is shown and can be selected and copied, but not changed. */
  readOnly?: boolean;
}) {
  const parent = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const validity = useRef(new Compartment());
  const writing = useRef(new Compartment());
  const start = useRef({ initial, invalid, readOnly });

  useImperativeHandle(
    handle,
    () => ({
      focus(caret) {
        const editor = view.current;
        if (!editor) return;
        if (caret !== undefined) {
          editor.dispatch({ selection: { anchor: Math.min(caret, editor.state.doc.length) }, scrollIntoView: true });
        }
        editor.focus();
      },
    }),
    [],
  );

  useEffect(() => {
    const element = parent.current;
    if (!element) return;
    const { initial: text, invalid: marked, readOnly: locked } = start.current;
    const created = new EditorView({
      parent: element,
      state: EditorState.create({
        doc: text,
        extensions: [
          isCrlfOnly(text)
            ? [
                EditorState.lineSeparator.of("\r\n"),
                // The document splits inserted text on its separator only: pasted `\n` would stay inside a line.
                EditorView.clipboardInputFilter.of((pasted) => pasted.replace(/\r\n?|\n/g, "\r\n")),
              ]
            : [],
          markdown({ base: markdownLanguage }),
          history(),
          drawSelection(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({ "aria-label": "Description" }),
          validity.current.of(EditorView.contentAttributes.of(marked ? { "aria-invalid": "true" } : {})),
          writing.current.of(writability(locked)),
          placeholder(PLACEHOLDER),
          syntaxHighlighting(highlight),
          theme,
          EditorView.domEventHandlers({
            focus: () => {
              host.focused();
            },
            blur: () => {
              host.blurred();
            },
          }),
          EditorView.updateListener.of((update) => {
            if (!update.docChanged) return;
            const remote = update.transactions.every((transaction) => transaction.annotation(remoteChange));
            host.edited(update.state.sliceDoc(), !remote);
          }),
        ],
      }),
    });
    view.current = created;
    const port: EditorPort = {
      show(text) {
        // Positions of the document count a line break as one, as `toString` writes it.
        const held = created.state.doc.toString();
        const next = normalizeBreaks(text);
        if (held === next) return;
        const shorter = Math.min(held.length, next.length);
        let head = 0;
        while (head < shorter && held[head] === next[head]) head++;
        let tail = 0;
        while (tail < shorter - head && held[held.length - 1 - tail] === next[next.length - 1 - tail]) tail++;
        created.dispatch({
          changes: {
            from: head,
            to: held.length - tail,
            insert: next.slice(head, next.length - tail).replaceAll("\n", created.state.lineBreak),
          },
          annotations: [remoteChange.of(true), Transaction.addToHistory.of(false)],
        });
      },
    };
    host.attach(port, created.state.sliceDoc());
    return () => {
      host.detach(port);
      created.destroy();
      view.current = null;
    };
  }, [host]);

  useEffect(() => {
    view.current?.dispatch({
      effects: validity.current.reconfigure(
        EditorView.contentAttributes.of(invalid ? { "aria-invalid": "true" } : {}),
      ),
    });
  }, [invalid]);

  useEffect(() => {
    view.current?.dispatch({ effects: writing.current.reconfigure(writability(readOnly)) });
  }, [readOnly]);

  return <div data-slot="description-editor" ref={parent} />;
}
