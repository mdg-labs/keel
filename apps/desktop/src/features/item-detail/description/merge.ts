/**
 * The three-way merge that brings a change of the core into text that is being edited.
 *
 * `remoteEdits(base, local, remote)` takes `base` (the last text known from the core), `local` (the
 * text of the editor, which may hold typing that is not saved) and `remote` (the text the core holds
 * now), and gives the edits that turn `local` into the merged text. It is a pure function of the
 * three texts, and the rule is:
 *
 * - A text is a list of lines: the text between line breaks (`\n` or `\r\n`). The text after the
 *   last break is a line too (empty when the text ends with a break), so a missing final newline is
 *   not a change of the last line. Lines are compared by their content, not by their break.
 * - `base` to `local` and `base` to `remote` are each cut into changes: a changed line, a deleted
 *   line or a line inserted at a position between two lines. Lines that were replaced by as many
 *   others are paired one by one; when a block was replaced by a different number of lines the
 *   first ones are paired and the rest are deletions or insertions after them. A run of deleted
 *   lines is one change per line, so a clash with one of them leaves the others applicable.
 * - A remote change is applied, at the place the lines have in `local`, wherever the user did not
 *   change the same lines. It is not applied when the user changed one of the lines it changes (the
 *   user's lines stay, and what is saved overwrites the remote change in those lines), or when the
 *   user's change deleted lines on both sides of an insertion.
 * - An insertion is a change at its position only: it does not clash with a change of the lines
 *   beside it, but it does clash with a run of deleted lines it falls inside of, on both sides. Two different insertions at the same position are both kept, the user's first. The
 *   same change made on both sides is applied once.
 * - Lines that are kept keep their own break, and a line that takes the place of one keeps that
 *   line's break. Lines that the remote text brings in keep the breaks they have there; a line
 *   without one gets the first break `local` has, or `\n`.
 *
 * Two things follow: with no local change the result is `remote` (in its line content), and with no
 * remote change it is `local`.
 *
 * One case overwrites remote text in lines the user did not change: when the number of lines of the
 * two compared texts multiplied is beyond `LCS_CELLS`, the lines between their common beginning and
 * end are one change, which clashes with every change of the other side that touches it. Remote
 * changes inside it are then not applied, and saving the local text overwrites them.
 */

/** A replacement of `from` to `to` (offsets in the text it applies to) by `insert`. */
export type Edit = { from: number; to: number; insert: string };

/**
 * `a[aFrom, aTo)` (line indices) became `b[bFrom, bTo)`. `runFrom` and `runTo` are the lines of `a`
 * of the run of deleted lines this hunk belongs to (the hunk's own lines for any other change).
 */
type Hunk = { aFrom: number; aTo: number; bFrom: number; bTo: number; runFrom: number; runTo: number };

/** The longest-common-subsequence table is skipped (one hunk is reported) beyond this many cells. */
export const LCS_CELLS = 4_000_000;

type Lines = {
  /** The content of each line. */
  lines: string[];
  /** The break before each line; none before the first. */
  breaks: string[];
  /** The offset of the start of each line's content. */
  starts: number[];
  length: number;
};

function parse(text: string): Lines {
  const parts = text.split(/(\r\n|\n)/);
  const lines: string[] = [];
  const breaks: string[] = [""];
  const starts: number[] = [];
  let at = 0;
  parts.forEach((part, index) => {
    if (index % 2 === 0) {
      lines.push(part);
      starts.push(at);
    } else {
      breaks.push(part);
    }
    at += part.length;
  });
  return { lines, breaks, starts, length: text.length };
}

/** The changes from `a` to `b`, in order, as described at the top of the file. */
function hunksOf(a: string[], b: string[]): Hunk[] {
  const shortest = Math.min(a.length, b.length);
  let head = 0;
  while (head < shortest && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < shortest - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const n = a.length - head - tail;
  const m = b.length - head - tail;
  if (n === 0 && m === 0) return [];
  const span = (aFrom: number, aTo: number, bFrom: number, bTo: number, run?: [number, number]): Hunk => ({
    aFrom: head + aFrom,
    aTo: head + aTo,
    bFrom: head + bFrom,
    bTo: head + bTo,
    runFrom: head + (run?.[0] ?? aFrom),
    runTo: head + (run?.[1] ?? aTo),
  });
  if (n * m > LCS_CELLS) return [span(0, n, 0, m)];

  const width = m + 1;
  const table = new Int32Array((n + 1) * width);
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      table[i * width + j] =
        a[head + i] === b[head + j]
          ? (table[(i + 1) * width + j + 1] as number) + 1
          : Math.max(table[(i + 1) * width + j] as number, table[i * width + j + 1] as number);
    }
  }

  const hunks: Hunk[] = [];
  // A run of lines that differ: the first ones are paired, the rest is a deletion or an insertion.
  const block = (i0: number, i1: number, j0: number, j1: number) => {
    const paired = Math.min(i1 - i0, j1 - j0);
    for (let k = 0; k < paired; k++) hunks.push(span(i0 + k, i0 + k + 1, j0 + k, j0 + k + 1));
    for (let k = i0 + paired; k < i1; k++) hunks.push(span(k, k + 1, j1, j1, [i0 + paired, i1]));
    if (j1 - j0 > paired) hunks.push(span(i1, i1, j0 + paired, j1));
  };
  let i = 0;
  let j = 0;
  let open: { i: number; j: number } | null = null;
  while (i < n && j < m) {
    if (a[head + i] === b[head + j]) {
      if (open) block(open.i, i, open.j, j);
      open = null;
      i++;
      j++;
    } else {
      open ??= { i, j };
      if ((table[(i + 1) * width + j] as number) >= (table[i * width + j + 1] as number)) i++;
      else j++;
    }
  }
  if (i < n || j < m) open ??= { i, j };
  if (open) block(open.i, n, open.j, m);
  return hunks;
}

/**
 * How many lines differ between `a` and `b`: the larger side of each change from one to the other.
 * It tells which of two texts a third was made from, by which one it is closer to.
 */
export function changedLines(a: string, b: string): number {
  return hunksOf(parse(a).lines, parse(b).lines).reduce(
    (sum, hunk) => sum + Math.max(hunk.aTo - hunk.aFrom, hunk.bTo - hunk.bFrom),
    0,
  );
}

/** Whether two changes of the same base touch the same lines (see the top of the file). */
function clash(a: Hunk, b: Hunk): boolean {
  const insertA = a.aFrom === a.aTo;
  const insertB = b.aFrom === b.aTo;
  if (insertA && insertB) return false;
  if (insertA) return b.runFrom < a.aFrom && a.aFrom < b.runTo;
  if (insertB) return a.runFrom < b.aFrom && b.aFrom < a.runTo;
  return a.aFrom < b.aTo && b.aFrom < a.aTo;
}

type Line = { content: string; before: string; after: string };

/** A change to `local`: its lines `[from, to)` become `lines`. */
type LineEdit = { from: number; to: number; lines: Line[] };

function toEdit(local: Lines, edit: LineEdit): Edit {
  const count = local.lines.length;
  // Where the break before a line starts, which is where the line's own part of the text begins.
  const startOf = (index: number) =>
    index >= count ? local.length : index === 0 ? 0 : (local.starts[index] as number) - (local.breaks[index] as string).length;
  const after = (index: number) => (index >= count ? local.length : (local.starts[index] as number));
  const { from, to, lines } = edit;
  // A line that takes the place of one of `local` keeps the break that line has.
  const breakBefore = (line: Line, position: number) =>
    from + position < to ? (local.breaks[from + position] as string) : line.before;
  if (from > 0) {
    return {
      from: startOf(from),
      to: startOf(to),
      insert: lines.map((line, position) => breakBefore(line, position) + line.content).join(""),
    };
  }
  // The change starts at the first line, which has no break before it.
  if (to === 0) {
    return { from: 0, to: 0, insert: lines.map((line) => line.content + line.after).join("") };
  }
  if (lines.length === 0) return { from: 0, to: after(to), insert: "" };
  return {
    from: 0,
    to: startOf(to),
    insert: lines.map((line, position) => (position === 0 ? "" : breakBefore(line, position)) + line.content).join(""),
  };
}

/**
 * The edits that bring the changes of `remote` over `base` into `local`, as described at the top of
 * the file. The offsets are those of `local`; the edits do not overlap.
 */
export function remoteEdits(base: string, local: string, remote: string): Edit[] {
  const b = parse(base);
  const l = parse(local);
  const r = parse(remote);
  const theirs = hunksOf(b.lines, r.lines);
  if (theirs.length === 0) return [];
  const ours = hunksOf(b.lines, l.lines);
  const fallback = l.breaks.find((text) => text !== "") ?? "\n";
  const lineOf = (index: number): Line => ({
    content: r.lines[index] as string,
    before: index === 0 ? fallback : (r.breaks[index] as string),
    after: index + 1 < r.lines.length ? (r.breaks[index + 1] as string) : fallback,
  });

  const edits: LineEdit[] = [];
  for (const hunk of theirs) {
    const theirLines = r.lines.slice(hunk.bFrom, hunk.bTo);
    const already = ours.some(
      (own) =>
        own.aFrom === hunk.aFrom &&
        own.aTo === hunk.aTo &&
        own.bTo - own.bFrom === theirLines.length &&
        theirLines.every((line, index) => line === l.lines[own.bFrom + index]),
    );
    if (already || ours.some((own) => clash(hunk, own))) continue;
    let shift = 0;
    for (const own of ours) {
      if (own.aTo <= hunk.aFrom) shift += own.bTo - own.bFrom - (own.aTo - own.aFrom);
    }
    const lines: Line[] = [];
    for (let index = hunk.bFrom; index < hunk.bTo; index++) lines.push(lineOf(index));
    const last = edits.at(-1);
    if (last && last.to === hunk.aFrom + shift) {
      last.to = hunk.aTo + shift;
      last.lines.push(...lines);
    } else {
      edits.push({ from: hunk.aFrom + shift, to: hunk.aTo + shift, lines });
    }
  }
  return edits.map((edit) => toEdit(l, edit));
}

/** `text` with `edits` (offsets of `text`, ordered, not overlapping) made. */
export function applyEdits(text: string, edits: Edit[]): string {
  let out = "";
  let at = 0;
  for (const edit of edits) {
    out += text.slice(at, edit.from) + edit.insert;
    at = edit.to;
  }
  return out + text.slice(at);
}
