# Spike: description editor, Tiptap, CodeMirror 6 or a textarea

- Item: #76 (M2), decision: [ADR-0009](../adr/0009-ui-stack.md) "Implementation notes", Q9 in
  [open questions](../open-questions.md)
- Code: `spikes/description-editor/` (standalone Vite project and its own minimal Tauri shell;
  nothing is added to `apps/desktop`, its `package.json` is unchanged)
- Raw results: `spikes/description-editor/measurements/dev.jsonl` and `prod.jsonl` (one JSON record
  per line, every number below comes from them), screenshots in
  `spikes/description-editor/screenshots/`
- Date: 2026-12-12, Windows 11 Pro 10.0.26300, WebView2 158.0.4370.61 (`Edg/158.0.0.0`), Node
  26.13.1, pnpm 12.26.0, rustc 1.100.1, React 19.3.1

## Verdict

**CodeMirror 6 as a Markdown source editor** (`@codemirror/view` 6.44.3, `@codemirror/state` 6.7.6,
`@codemirror/lang-markdown` 6.5.3, MIT), under three conditions that issue #77 must keep:

1. **Pass criterion** (byte-identical round trip on the fixture set, no known React 19 blocker): met
   on all 12 fixtures of the eight required groups; on the 10 extra edge cases it holds for 9 with
   the default configuration and for all 10 when the editor keeps the text's line ending
   (`EditorState.lineSeparator`, saved through `state.sliceDoc()`). The default `doc.toString()`
   turns CRLF into LF, so #77 must use that line-ending handling or normalise line endings in the
   command layer.
2. **Kill criterion** (any rewrite of untouched Markdown rules a candidate out): **Tiptap is ruled
   out.** Load then save without an edit changed 12 of 12 fixture files and 8 of 10 edge cases, and
   some of the changes lose content or meaning, not only layout.
3. The plain textarea with a rendered preview also passes both criteria. CodeMirror is chosen over it
   because it is the only candidate that kept both the caret and the undo history when the text
   changed underneath the user in every case tried (the integration in this spike: a minimal-diff change kept out of
   the undo history), which matters once sync makes external changes routine. The price is 172.8 KB
   gzipped against 18.7 KB for the textarea and its preview.

| Criterion (item #76) | Tiptap 3.35.2 + Markdown | CodeMirror 6 (lang-markdown) | Textarea + `marked` preview |
|---|---|---|---|
| Load then save, 12 fixture files byte-identical | **0 of 12** | **12 of 12** | **12 of 12** |
| Same, 10 edge cases | 2 of 10 | 9 of 10 (CRLF to LF); 10 of 10 with line-ending handling | 9 of 10 (CRLF to LF, not configurable) |
| Saved text stable on a second load and save | 18 of 22 | 22 of 22 | 22 of 22 |
| One typed character, rest of the text untouched (21 fixtures) | 1 of 21 | 20 of 21 (CRLF) | 20 of 21 (CRLF) |
| External change while typing (`preserve` integration), caret and undo kept | caret kept in 3 of 4 cases; undo also removed the remote text in 3 of 4 | **both kept in all 4** | caret kept in all 4, **undo history lost** |
| Added gzipped JS + CSS (baseline: React and the harness) | 158.8 KB | 172.8 KB | 18.7 KB |
| React 19.3.1 Strict Mode, WebView2 | no error, one editor per mount | no error, one editor per mount | no error, one editor per mount |
| Production packages added | 58 | 22 | 1 |
| License | MIT (all 58) | MIT (all 22) | MIT |

## Pass and kill criteria applied

- **Pass:** byte-identical round trip on the whole fixture set and no known React 19 blocker.
  CodeMirror and the textarea pass on the 12 fixture files; the CRLF edge case needs the handling
  named in the verdict. Tiptap fails. No candidate showed a React 19 problem in the lifecycle test;
  the candidates' issue trackers were not searched, so "no known blocker" means "none seen here".
- **Kill:** any rewrite of untouched Markdown. Tiptap rewrote untouched Markdown in every fixture
  file, so it is ruled out; applying the criterion to the textarea and CodeMirror leaves only the
  CRLF case above.

## Setup

### What was built

`spikes/description-editor/` is a Vite 8 + React 19.3.1 page with Keel's token sets (copied from
`apps/desktop/src/styles/globals.css`) and one candidate per file in `src/candidates/`:

- **Tiptap:** `@tiptap/starter-kit`, `@tiptap/markdown` (the official Markdown extension, Markdown
  in through `contentType: "markdown"` and out through `editor.getMarkdown()`), task lists
  (`@tiptap/extension-list`) and tables (`@tiptap/extension-table`), all 3.35.2.
- **CodeMirror 6:** `EditorView` mounted directly (no React wrapper) with `markdown({ base:
  markdownLanguage })` (GFM tables, task lists, strikethrough), history, the default keymap,
  line wrapping, and a `HighlightStyle` whose colours are Keel tokens. Fenced-code language
  highlighting (`@codemirror/language-data`) is not included.
- **Textarea:** a plain `<textarea>` (the coss `Textarea` renders one through Base UI's
  `Field.Control`) next to a preview rendered by `marked` 18.4.1 with raw HTML escaped.

Each candidate is a React component that takes the core's text as `value` and reports user edits
through `onChange`. An external change (a new `value`) is applied in one of two modes: `replace`
(set the whole text) and `preserve` (the integration that tries to keep caret and undo: Tiptap
replaces only the differing ProseMirror span with `findDiffStart`/`findDiffEnd`, CodeMirror
dispatches the minimal prefix/suffix change with `Transaction.addToHistory` off, the textarea maps
the selection through the same minimal change).

The fixture set is `spikes/description-editor/fixtures/*.md` (12 files: headings in ATX, setext and
closed styles; dash, star, plus and ordered lists with nesting and loose items; task lists; fenced,
tilde and indented code; inline, reference and auto links; padded and unpadded tables; hard breaks
by spaces and backslash; German umlauts, typographic quotes and characters outside the BMP;
emphasis variants and escapes; quotes and rules; a realistic agent-written description; a plain
description) and 10 edge cases in `src/fixtures.ts` (empty text, no or several trailing newlines,
CRLF, decomposed umlauts, raw HTML, trailing whitespace, blank lines, non-breaking spaces, tab
indentation).

### Harness

`measure.mjs` drives the page over the Chrome DevTools Protocol with real key events
(`Input.dispatchKeyEvent`). The page runs in the spike's own Tauri shell (`src-tauri/`, Tauri 2,
the same shape as the Gantt spike's), so the engine is the WebView2 runtime the product uses. The
shell's WebView2 profile lives under the ignored `src-tauri/target/` folder.

```bash
bash spikes/description-editor/run.sh dev    # Vite dev server: React in development mode
bash spikes/description-editor/run.sh prod   # production build served by `vite preview`
```

`run.sh` installs with `--frozen-lockfile`, type-checks, builds the page five times
(`CANDIDATE=none|tiptap|codemirror|textarea|all`), builds the shell, starts the server (port 1548)
and the shell with a DevTools port, runs `measure.mjs`, and stops exactly the two process trees it
started. Tests can be named: `run.sh prod roundtrip edit lifecycle refresh undotrace keyboard theme
bundle deps`. The results below are from one full run of each mode (`dev` for the browser tests,
`prod` for all tests including `bundle` and `deps`).

## Round-trip fidelity

`window.__spike.roundTrips(name)` loads each fixture into the candidate on a detached element, with
no edit, and reads the text back (`editor.getMarkdown()`, `state.doc.toString()`,
`textarea.value`). The command:

```bash
bash spikes/description-editor/run.sh prod roundtrip
```

| Fixture | Tiptap, lines changed of total | CodeMirror | Textarea |
|---|---|---|---|
| 01-headings | 6 of 24 | identical | identical |
| 02-lists | 15 of 36 | identical | identical |
| 03-task-lists | 6 of 13 | identical | identical |
| 04-code-blocks | 8 of 30 | identical | identical |
| 05-links | 8 of 16 | identical | identical |
| 06-tables | 11 of 17 | identical | identical |
| 07-hard-breaks | 3 of 13 | identical | identical |
| 08-umlauts | 1 of 14 (final newline) | identical | identical |
| 09-emphasis | 7 of 12 | identical | identical |
| 10-quotes-rules | 4 of 17 | identical | identical |
| 11-realistic | 6 of 30 | identical | identical |
| 12-simple | 1 of 9 (final newline) | identical | identical |
| e01 empty, e02 no final newline | identical | identical | identical |
| e03 several trailing newlines, e05 decomposed umlauts, e07 trailing space, e08 blank lines, e09 non-breaking space | final newline or blank lines changed | identical | identical |
| e04 CRLF | LF, a blank line added | LF | LF |
| e06 raw HTML | tags turned to Markdown, comment and block HTML dropped | identical | identical |
| e10 tab-indented list | two-space indent, final newline dropped | identical | identical |

What Tiptap changed in the fixture files (from the `removedLines`/`addedLines` fields of the
records):

- **Cosmetic rewrites:** setext and closed headings become ATX; `*` and `+` bullets become `-`;
  `[X]` becomes `[x]`; `~~~` and longer fences become three backticks; `_em_` and `__strong__`
  become `*` and `**`; `***`, `___` and `- - -` become `---`; a backslash hard break becomes two
  spaces; table cells are re-padded and the delimiter row is rewritten; inline code with a backtick
  loses its padding; a final newline is dropped.
- **Changes of content or meaning:** an indented code block becomes a fenced one; reference links
  and autolinks are inlined or turned into links to themselves, and `[collapsed reference][]`
  becomes the literal text `\[collapsed reference\]`; ordered task items (`1. [ ] …`) become the
  literal text `1. \[ \]`; separate ordered lists are merged and renumbered (`4.` to `8.`); `&copy;` becomes `&amp;copy;`;
  in the edge cases raw HTML is converted or deleted.
- **Not a fixed point:** loading and saving the saved text again changed it for 02-lists,
  04-code-blocks, 06-tables and 11-realistic (18 of 22 fixtures are stable). The same text would be
  rewritten again on every save.

CodeMirror and the textarea return the text they were given for every fixture file. Their one
difference is CRLF: both split on `\r\n` and join with `\n`. The textarea's `value` does the same
and has no setting; CodeMirror keeps `\r\n` when `EditorState.lineSeparator.of("\r\n")` is set for a
text whose every line break is `\r\n` and the text is saved with `state.sliceDoc()` (the
`codemirror+eol` rows: 22 of 22 identical). Mixed line endings are not handled by that setting.
The core stores description text as given (no line-ending normalisation in `keel-core`), so a CLI or
MCP client on Windows can write CRLF.

## Edit one place

`window.__spike.edits(name)` loads a fixture, inserts one `X` after an anchor text
(`fixtures/edits.json`), saves, and compares with the original. This is what `SetDescription`'s text
difference would see.

```bash
bash spikes/description-editor/run.sh prod edit
```

| | Tiptap | CodeMirror | Textarea |
|---|---|---|---|
| Result is the original plus the one `X` (21 fixtures) | 1 | 20 | 20 |
| Fixture files with other lines rewritten | 12 of 12 | 0 of 12 | 0 of 12 |
| Median share of lines rewritten (fixture files) | 0.304 | 0.061 (the edited line) | 0.061 (the edited line) |

CodeMirror and the textarea fail only on CRLF (5 of 6 lines lose their `\r`). With Tiptap one
keystroke rewrites the formatting of text nobody touched, so concurrent edits to that text would
conflict in the CRDT text container.

## Text changes underneath (`core-changed` while typing)

The page holds the core's text as state and passes it as `value`. The test mounts a fixture,
places the caret after a known phrase with `placeCaretAfter`, types `XY` with real key events, then
sets a new core text (the saved text with a remote line added before the caret, or after it, or
unchanged), types `Z` after 700 ms, and presses Ctrl+Z twice. Command:
`bash spikes/description-editor/run.sh prod refresh undotrace`; 36 records (3 candidates, 2 modes,
3 scenarios, 2 fixtures) per mode, identical in `dev` and `prod`.

On `11-realistic.md` (the fixture with the longest saved text; `12-simple.md` gives the same except
where noted):

| Mode, remote change | Tiptap | CodeMirror | Textarea |
|---|---|---|---|
| `replace`, before the caret | caret jumps to the end of the document | caret jumps to the start | caret jumps to the end |
| `replace`, after the caret | caret jumps to the end of the document | caret jumps to the start | caret jumps to the end |
| `preserve`, before the caret | 11-realistic: caret lost (it lands inside the code block); 12-simple: kept | **kept** | **kept** |
| `preserve`, after the caret | kept | **kept** | **kept** |
| `preserve`, unchanged text (echo of the user's own save) | kept | kept | kept |
| Undo after `preserve` (Ctrl+Z twice) | removes `Z`, then `XY` **and the remote text** (3 of 4 cases; 12-simple, change after the caret: remote text stays) | removes `Z`, then `XY`, remote text stays | removes `Z`; `XY` can no longer be undone (history cleared) |
| `onChange` during the refresh | 0 | 0 | 0 |

- Focus stayed in every case, and no refresh produced a save.
- Tiptap's `preserve` loses the caret on `11-realistic.md` because loading the saved Markdown back
  does not give the same ProseMirror document (the fixture is one of the four that do not survive a
  second save), so the differing span reaches the caret. With a stable fixture the caret survives.
- In Tiptap the refresh compares `editor.getMarkdown()` with the core's text, since the editor
  never holds the unnormalised original; the first save after an agent wrote the description
  therefore already differs.
- `undotrace` prints the text after each step for `12-simple.md` with a remote line before the
  caret: after the second undo Tiptap's text has no `REMOTE first line`, CodeMirror's does. The
  cause for Tiptap was not isolated.

## React 19 Strict Mode and WebView2

All runs are in WebView2 (`Edg/158.0.4370.61` from `Browser.getVersion`). `lifecycle` mounts and
unmounts each candidate 10 times in `<StrictMode>` and without it, in the dev build (effects run
twice: `onReady` was called twice per mount) and the production build (once).

| 10 mount/unmount cycles | Tiptap | CodeMirror | Textarea |
|---|---|---|---|
| Editors in the DOM per mount / left after unmount | 1 / 0 | 1 / 0 | 1 / 0 |
| `onChange` calls during mount | 0 | 0 | 0 |
| Console errors or warnings, page exceptions | 0, 0 | 0, 0 | 0, 0 |
| Heap change after 10 cycles, KB (dev Strict Mode, dev, prod Strict Mode, prod) | 1094, 981, 691, 1151 | 214, 212, 455, 454 | 134, 95, 96, 90 |

The heap figures are one garbage-collected measurement each and vary between runs of the same
configuration (CodeMirror: 214 in dev, 455 in prod); no verdict depends on them. Tiptap's
`useEditor` created one editor per mount under Strict Mode in this run; CodeMirror needs a create
and destroy pair in one effect, which Strict Mode exercises.

## Bundle size

`bundle` gzips (level 9) every JS and CSS file of one production build per candidate and subtracts
the `none` build (React 19.3.1, the harness, the 22 fixtures as strings and the token CSS: 71.4 KB
gzipped JS, 3.8 KB CSS; KB is 1,024 bytes throughout). The candidate CSS is the spike's own typography (Tiptap needs it for
headings, lists and tables; the textarea for its preview).

```bash
bash spikes/description-editor/run.sh prod bundle
```

| Added | Tiptap | CodeMirror | Textarea + `marked` |
|---|---|---|---|
| JS gzip | 158.2 KB | 172.8 KB | 18.2 KB |
| CSS gzip | 0.6 KB | 0 | 0.5 KB |
| Total gzip | **158.8 KB** | **172.8 KB** | **18.7 KB** |
| Total brotli | 134.4 KB | 146.1 KB | 17.0 KB |
| JS raw | 506.2 KB | 502.6 KB | 59.7 KB |

`@codemirror/lang-markdown` depends on `@codemirror/lang-html`, which brings the CSS and JavaScript
language packages, so CodeMirror with Markdown is larger than Tiptap here. Both load only when the
description is opened if the editor is a lazy chunk.

## Keyboard accessibility and dark mode

`keyboard` (real Tab, Shift+Tab, Ctrl+B events and the accessibility tree through
`Accessibility.getPartialAXTree`):

| | Tiptap | CodeMirror | Textarea |
|---|---|---|---|
| Role and name in the accessibility tree | textbox "Description" | textbox "Description" | textbox "Description" |
| Tab from the preceding button reaches the editor | yes | yes | yes |
| Tab from a paragraph leaves the editor | no: next stop is a task-item checkbox inside it | yes (next button) | yes (next focusable, a preview link) |
| Tab in an ordered-list item | stays and indents (the text changes) | leaves, no change | leaves, no change |
| Shift+Tab from the next button | lands on an input inside the editor (a task checkbox) | the editor | a preview link |
| Ctrl+B wraps typed text in `**` | yes | no (no formatting shortcuts) | no |

None of them traps focus permanently: Tiptap's Tab in a list indents, and Tab elsewhere moves on.
CodeMirror does not bind Tab, so keyboard users leave the editor with Tab (the spike did not add
`indentWithTab`). Screen readers (NVDA, Narrator) were not run.

`theme` toggles `.dark` on `<html>` with an editor mounted and reads the computed colours and a
screenshot (`spikes/description-editor/screenshots/`). Every candidate's text, link, code and
muted colours are Keel tokens, so the toggle restyles without a remount: text contrast against the
editor surface is 15.13 (light) and 16.60 (dark) for all three; the lowest contrast of any text
colour in the editor was 5.57 and 4.65 for Tiptap and the textarea preview (muted blockquote) and
5.36 and 4.65 for CodeMirror (`--success-foreground` inline code and `--muted-foreground` marks).
All pass 4.5:1. Tiptap and the textarea preview need their own typography CSS; CodeMirror needs a
`HighlightStyle` and an `EditorView.theme`.

## License and maintenance

All production packages of the spike are MIT (`pnpm licenses list --prod`: 81 MIT, plus
`@fontsource-variable/inter` OFL-1.1, which is the spike's font, not a candidate). No GPL or AGPL.
Registry `time.modified`, read on 2026-12-12: `@tiptap/core` 2026-12-07, `prosemirror-model`
2026-11-08, `@codemirror/view` 2026-12-10, `@lezer/markdown` 2026-11-30, `marked` 2026-12-08, all
with releases in the last two months. `@tiptap/react` declares peer support for React 17, 18 and
19. Tiptap's paid extensions are not used. This is the dependency justification #77 can reuse:
CodeMirror adds six direct dependencies (`@codemirror/commands`, `lang-markdown`, `language`, `state`,
`view` and `@lezer/highlight`), 22 packages in all, every one MIT.

## Not measured

- Screen reader behaviour, IME composition, touch input and text drag and drop (no input method or
  assistive technology was driven).
- Rendering Markdown for the read-only view of a description; the item is about the editor.
- CodeMirror's list continuation and other `lang-markdown` key handling, and fenced-code
  highlighting.
- The CRLF line-ending handling was measured for the round trip only, not inside the React
  component or the edit and refresh tests.
- Large descriptions (performance beyond the 4 KB fixtures).

## Consequences

- **Q9** is decided: CodeMirror 6 as a Markdown source editor.
- **ADR-0009** gets the decision under "Implementation notes".
- **#77** (the description section) builds on `spikes/description-editor/src/candidates/codemirror.tsx`:
  minimal-diff external refresh with `Transaction.addToHistory.of(false)` and an annotation that
  keeps refreshes out of `onChange`; save with `state.sliceDoc()` and a line-separator setting
  when the text is CRLF-only (or normalise line endings in the command layer, a decision for that
  item); an `aria-label` on `.cm-content`; Keel tokens for the highlight style; the editor as a
  lazy chunk.
- Reading Markdown as rendered HTML (a preview or a read-only view) is a separate choice; `marked`
  with raw HTML escaped worked in the spike.
- The kill criterion leaves Tiptap out for as long as `@tiptap/markdown` serialises a document it
  parsed differently from the source. A later rich-text editor would need a different storage
  contract (the editor's own document in the CRDT), which Q9 rules out for now (descriptions are Markdown in a plain CRDT text container).
