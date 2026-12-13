import { Editor, type Extensions } from "@tiptap/core";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Markdown } from "@tiptap/markdown";
import { EditorContent, useEditor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { useEffect, useRef } from "react";
import "./tiptap.css";
import type { Candidate, CandidateProps, EditorHandle } from "./types";

// StarterKit (paragraphs, headings, lists, blockquote, code block, hard break, rule, bold, italic,
// strike, code, link, history), the Markdown extension, task lists and tables.
const extensions = (): Extensions => [
  StarterKit,
  Markdown,
  TaskList,
  TaskItem.configure({ nested: true }),
  TableKit,
];

function findText(editor: Editor, needle: string): number {
  let found = -1;
  editor.state.doc.descendants((node, pos) => {
    if (found >= 0 || !node.isText || !node.text) return found < 0;
    const at = node.text.indexOf(needle);
    if (at >= 0) found = pos + at + needle.length;
    return found < 0;
  });
  if (found < 0) throw new Error(`"${needle}" is not inside one text node of the Tiptap document`);
  return found;
}

function headless(text: string): Editor {
  return new Editor({
    element: document.createElement("div"),
    extensions: extensions(),
    content: text,
    contentType: "markdown",
  });
}

// Parses the Markdown to a ProseMirror document and replaces only the span that differs from the
// open one, as a step the selection maps through and that is kept out of the undo history.
function applyAsMinimalStep(editor: Editor, markdown: string): void {
  const next = editor.schema.nodeFromJSON(editor.markdown?.parse(markdown));
  const current = editor.state.doc;
  const start = current.content.findDiffStart(next.content);
  if (start === null) return;
  const end = current.content.findDiffEnd(next.content);
  if (!end) return;
  let { a: endCurrent, b: endNext } = end;
  const overlap = start - Math.min(endCurrent, endNext);
  if (overlap > 0) {
    endCurrent += overlap;
    endNext += overlap;
  }
  editor.view.dispatch(
    editor.state.tr
      .replace(start, endCurrent, next.slice(start, endNext))
      .setMeta("addToHistory", false)
      .setMeta("preventUpdate", true),
  );
}

function handleFor(editor: Editor): EditorHandle {
  return {
    getText: () => editor.getMarkdown(),
    focus: () => void editor.commands.focus(),
    placeCaretAfter: (needle) => {
      editor.commands.setTextSelection(findText(editor, needle));
      editor.commands.focus();
    },
    caret: () => {
      const { $from } = editor.state.selection;
      const text = $from.parent.textContent;
      return {
        before: text.slice(Math.max(0, $from.parentOffset - 12), $from.parentOffset),
        after: text.slice($from.parentOffset, $from.parentOffset + 12),
        focused: editor.isFocused,
      };
    },
  };
}

function TiptapEditor({ value, refreshMode, onChange, onReady }: CandidateProps) {
  const onChangeRef = useRef(onChange);
  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  const editor = useEditor({
    extensions: extensions(),
    content: value,
    contentType: "markdown",
    editorProps: {
      attributes: { "aria-label": "Description", class: "tiptap-content" },
    },
    onUpdate: ({ editor: e }) => onChangeRef.current(e.getMarkdown()),
  });

  useEffect(() => {
    if (editor) onReady(handleFor(editor));
  }, [editor, onReady]);

  // An external change: the Markdown the editor would save differs from the core's text.
  useEffect(() => {
    if (!editor || editor.getMarkdown() === value) return;
    if (refreshMode === "replace") {
      editor.commands.setContent(value, { contentType: "markdown", emitUpdate: false });
    } else {
      applyAsMinimalStep(editor, value);
    }
  }, [editor, value, refreshMode]);

  return <EditorContent editor={editor} className="editor-surface" />;
}

export const tiptap: Candidate = {
  name: "tiptap",
  Component: TiptapEditor,
  roundTrip(text) {
    const editor = headless(text);
    try {
      return editor.getMarkdown();
    } finally {
      editor.destroy();
    }
  },
  editOnce(text, after) {
    const editor = headless(text);
    try {
      editor.view.dispatch(editor.state.tr.insertText("X", findText(editor, after)));
      return editor.getMarkdown();
    } finally {
      editor.destroy();
    }
  },
};
