import { Marked } from "marked";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { mapOffset } from "../diff";
import "./textarea.css";
import type { Candidate, CandidateProps, EditorHandle } from "./types";

// The preview renders Markdown to HTML. Raw HTML in a description is shown as text, never injected.
const escapeHtml = (text: string) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const renderer = new Marked({ gfm: true, renderer: { html: ({ text }) => escapeHtml(text) } });

function handleFor(area: HTMLTextAreaElement): EditorHandle {
  return {
    getText: () => area.value,
    focus: () => area.focus(),
    placeCaretAfter: (needle) => {
      const at = area.value.indexOf(needle);
      if (at < 0) throw new Error(`"${needle}" is not in the textarea`);
      area.focus();
      area.setSelectionRange(at + needle.length, at + needle.length);
    },
    caret: () => ({
      before: area.value.slice(Math.max(0, area.selectionStart - 12), area.selectionStart),
      after: area.value.slice(area.selectionStart, area.selectionStart + 12),
      focused: document.activeElement === area,
    }),
  };
}

// A plain <textarea> (the coss Textarea renders one through Base UI's Field.Control) with a
// rendered preview next to it.
function TextareaEditor({ value, refreshMode, onChange, onReady }: CandidateProps) {
  const area = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(value);
  const pending = useRef<{ start: number; end: number } | null>(null);

  useEffect(() => {
    if (area.current) onReady(handleFor(area.current));
  }, [onReady]);

  // An external change: the core's text differs from what the textarea holds.
  useEffect(() => {
    const el = area.current;
    if (!el || el.value === value) return;
    if (refreshMode === "preserve") {
      pending.current = {
        start: mapOffset(el.value, value, el.selectionStart),
        end: mapOffset(el.value, value, el.selectionEnd),
      };
    }
    setText(value);
  }, [value, refreshMode]);

  useLayoutEffect(() => {
    if (pending.current && area.current) {
      area.current.setSelectionRange(pending.current.start, pending.current.end);
      pending.current = null;
    }
  }, [text]);

  return (
    <div className="textarea-split">
      <div className="editor-surface">
        <textarea
          ref={area}
          aria-label="Description"
          className="textarea-control"
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            onChange(event.target.value);
          }}
        />
      </div>
      <div
        className="textarea-preview"
        aria-label="Preview"
        role="region"
        // eslint-disable-next-line react/no-danger -- raw HTML is escaped by the renderer above
        dangerouslySetInnerHTML={{ __html: renderer.parse(text, { async: false }) }}
      />
    </div>
  );
}

export const textarea: Candidate = {
  name: "textarea",
  Component: TextareaEditor,
  roundTrip(text) {
    const el = document.createElement("textarea");
    el.value = text;
    return el.value;
  },
  editOnce(text, after) {
    const el = document.createElement("textarea");
    el.value = text;
    const at = el.value.indexOf(after);
    if (at < 0) throw new Error(`"${after}" is not in the textarea`);
    el.setRangeText("X", at + after.length, at + after.length, "end");
    return el.value;
  },
};
