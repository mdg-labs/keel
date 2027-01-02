/** The text with every line break written `\n`: what two descriptions are compared as. */
export function normalizeBreaks(text: string): string {
  return text.replace(/\r\n?/g, "\n");
}

/** Whether the text has line breaks and every one of them is `\r\n`. */
export function isCrlfOnly(text: string): boolean {
  return text.includes("\r\n") && !/(?<!\r)\n/.test(text) && !/\r(?!\n)/.test(text);
}

/** What an empty description says in the editor and in the rendered view. */
export const PLACEHOLDER = "Add a description. Markdown is supported.";

// Characters that end a paragraph or a line for the bidirectional algorithm.
// eslint-disable-next-line no-control-regex
const SEPARATORS = /[\x1c-\x1e\x85\u2028\u2029]/g;

/**
 * The text without the characters that set the direction of the text around them, and with a space
 * for each separator. Each can move what is drawn: the formatted view draws no text of a description
 * that holds one.
 */
export function withoutDirectionControls(text: string): string {
  return text.replace(/\p{Bidi_Control}/gu, "").replace(SEPARATORS, " ");
}

// A named, decimal or hexadecimal character reference, which is drawn as other characters than it
// is written with.
const CHARACTER_REFERENCE = /&(?:#\d{1,7}|#x[\da-f]{1,6}|[a-z][a-z\d]{1,31});/gi;

/**
 * Where in `source` the character `offset` of the rendered text `part` is written, when that can be
 * told: `part` is written exactly once in `source`, and no character reference is written there.
 */
export function sourceOffset(source: string, part: string, offset: number): number | undefined {
  const first = source.indexOf(part);
  if (part === "" || first === -1 || source.indexOf(part, first + 1) !== -1) return undefined;
  for (const reference of source.matchAll(CHARACTER_REFERENCE)) {
    if (reference.index < first + part.length && reference.index + reference[0].length > first) return undefined;
  }
  return first + offset;
}

/**
 * How deep the tokens of a description may be nested to be formatted; a list takes two levels.
 * Elements a few hundred deep stop the webview, and no one writes dozens of quotes into each other.
 */
export const MAX_DEPTH = 40;

const MAX_LENGTH = 15_000;
const MAX_CELLS = 20_000;
const MAX_REREAD = 2_500;

/**
 * Whether the parser may be given `source`. Its time grows with far more than the length of some
 * texts, and no list of those shapes is known to be complete: lines are read again at every level of
 * the list or quote they continue, and that with the square of their number. So the length of every
 * text is capped, at a size where the slowest shape that was measured opens in some tenths of a
 * second. Two things cost more than that within the length, and are counted over the lines between
 * two blank ones, which no table, quote or emphasis reaches across: a table has columns times rows
 * cells however little its rows hold, and emphasis and quoted lines are read again and again.
 */
export function fitsToParse(source: string): boolean {
  if (source.length > MAX_LENGTH) return false;
  let cells = 0;
  let reread = 0;
  let lines = 0;
  let pipes = 0;
  let marks = 0;
  let quoted = false;
  for (const line of [...source.split(/\r\n?|\n/), ""]) {
    if (/^ *$/.test(line)) {
      if (pipes > 0) cells += (pipes + 1) * lines;
      reread += (marks + (quoted ? lines : 0)) ** 2;
      lines = pipes = marks = 0;
      quoted = false;
      continue;
    }
    // The quote and list markers in front of the line.
    const [containers] = /^(?:[ \t>]|(?:[-+*]|\d{1,9}[.)])[ \t])*/.exec(line)!;
    if ((containers.match(/[>*+\-.)]/g)?.length ?? 0) > MAX_DEPTH) return false;
    lines += 1;
    pipes = Math.max(pipes, line.split("|").length - 1);
    marks += line.match(/[*_~]/g)?.length ?? 0;
    quoted ||= containers.includes(">");
  }
  return cells <= MAX_CELLS && reread <= MAX_REREAD ** 2;
}
