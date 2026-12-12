import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { Annotation, EditorState, type Extension, Transaction } from "@codemirror/state";
import { drawSelection, EditorView, keymap } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { useEffect, useRef } from "react";
import { minimalChange } from "../diff";
import type { Candidate, CandidateProps, EditorHandle } from "./types";

// Every colour is a Keel token, so toggling `.dark` on <html> restyles the editor without a remount.
const highlight = HighlightStyle.define([
  { tag: tags.heading, fontWeight: "600", color: "var(--foreground)" },
  { tag: tags.strong, fontWeight: "600" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: [tags.link, tags.url], color: "var(--info-foreground)" },
  { tag: tags.monospace, fontFamily: "var(--font-mono, ui-monospace, monospace)", color: "var(--success-foreground)" },
  { tag: [tags.processingInstruction, tags.contentSeparator, tags.quote], color: "var(--muted-foreground)" },
]);

const theme = EditorView.theme({
  "&": { color: "var(--foreground)", backgroundColor: "transparent", fontSize: "0.875rem" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono, ui-monospace, monospace)", lineHeight: "1.5", minHeight: "9rem" },
  ".cm-content": { padding: "0.5rem 0.75rem", caretColor: "var(--foreground)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--foreground)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": {
    background: "var(--accent)",
  },
});

const externalRefresh = Annotation.define<boolean>();

function extensions(extra: Extension[] = []): Extension[] {
  return [
    markdown({ base: markdownLanguage }),
    history(),
    drawSelection(),
    keymap.of([...defaultKeymap, ...historyKeymap]),
    EditorView.lineWrapping,
    EditorView.contentAttributes.of({ "aria-label": "Description" }),
    syntaxHighlighting(highlight),
    theme,
    ...extra,
  ];
}

// CodeMirror splits lines on \n, \r\n and \r and joins them with \n again. Setting the line separator
// keeps \r\n, but only for a text whose every line break is \r\n.
function lineEnding(text: string): Extension {
  const crlfOnly = text.includes("\r\n") && !/(^|[^\r])\n/.test(text) && !/\r(?!\n)/.test(text);
  return crlfOnly ? EditorState.lineSeparator.of("\r\n") : [];
}

function handleFor(view: EditorView): EditorHandle {
  return {
    getText: () => view.state.doc.toString(),
    focus: () => view.focus(),
    placeCaretAfter: (needle) => {
      const at = view.state.doc.toString().indexOf(needle);
      if (at < 0) throw new Error(`"${needle}" is not in the CodeMirror document`);
      view.dispatch({ selection: { anchor: at + needle.length } });
      view.focus();
    },
    caret: () => {
      const head = view.state.selection.main.head;
      const doc = view.state.doc;
      return {
        before: doc.sliceString(Math.max(0, head - 12), head),
        after: doc.sliceString(head, Math.min(doc.length, head + 12)),
        focused: view.hasFocus,
      };
    },
  };
}

function CodeMirrorEditor({ value, refreshMode, onChange, onReady }: CandidateProps) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const initial = useRef(value);
  const onChangeRef = useRef(onChange);
  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  useEffect(() => {
    // An update caused by `dispatch` with the userEvent annotation is a user edit; external
    // refreshes carry no annotation and never reach onChange.
    const listener = EditorView.updateListener.of((update) => {
      if (update.docChanged && !update.transactions.every((tr) => tr.annotation(externalRefresh))) {
        onChangeRef.current(update.state.doc.toString());
      }
    });
    const view = new EditorView({
      parent: host.current as HTMLElement,
      state: EditorState.create({ doc: initial.current, extensions: extensions([listener]) }),
    });
    viewRef.current = view;
    onReady(handleFor(view));
    return () => {
      view.destroy();
      viewRef.current = null;
    };
  }, [onReady]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const held = view.state.doc.toString();
    if (held === value) return;
    if (refreshMode === "replace") {
      view.dispatch({ changes: { from: 0, to: held.length, insert: value }, annotations: externalRefresh.of(true) });
    } else {
      const { start, fromEnd, toEnd } = minimalChange(held, value);
      view.dispatch({
        changes: { from: start, to: fromEnd, insert: value.slice(start, toEnd) },
        annotations: [externalRefresh.of(true), Transaction.addToHistory.of(false)],
      });
    }
  }, [value, refreshMode]);

  return <div ref={host} className="editor-surface" />;
}

export const codemirror: Candidate = {
  name: "codemirror",
  Component: CodeMirrorEditor,
  roundTrip(text) {
    const view = new EditorView({
      parent: document.createElement("div"),
      state: EditorState.create({ doc: text, extensions: extensions() }),
    });
    try {
      return view.state.doc.toString();
    } finally {
      view.destroy();
    }
  },
  roundTripEolAware(text) {
    const view = new EditorView({
      parent: document.createElement("div"),
      state: EditorState.create({ doc: text, extensions: [extensions(), lineEnding(text)] }),
    });
    try {
      // `doc.toString()` always joins with \n; `sliceDoc` joins with the configured separator.
      return view.state.sliceDoc();
    } finally {
      view.destroy();
    }
  },
  editOnce(text, after) {
    const view = new EditorView({
      parent: document.createElement("div"),
      state: EditorState.create({ doc: text, extensions: extensions() }),
    });
    try {
      const at = view.state.doc.toString().indexOf(after);
      if (at < 0) throw new Error(`"${after}" is not in the document`);
      view.dispatch({ changes: { from: at + after.length, insert: "X" } });
      return view.state.doc.toString();
    } finally {
      view.destroy();
    }
  },
};
