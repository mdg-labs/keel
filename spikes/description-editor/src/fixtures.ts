// The fixture set: the Markdown files in ../fixtures (one per feature group, exactly as stored on
// disk) and the edge cases that cannot live in a text file (line endings, Unicode normalization
// forms and whitespace that git or an editor would rewrite).
import edits from "../fixtures/edits.json";

const files = import.meta.glob("../fixtures/*.md", { query: "?raw", import: "default", eager: true }) as Record<
  string,
  string
>;

export interface Fixture {
  name: string;
  group: "file" | "edge";
  text: string;
  /** Text after which one character is inserted by the "edit one place" measurement; null for none. */
  editAfter: string | null;
}

export const fileFixtures: Fixture[] = Object.entries(files)
  .map(([path, text]) => {
    const name = path.split("/").pop() as string;
    const editAfter = (edits as Record<string, string>)[name];
    if (!editAfter) throw new Error(`fixtures/edits.json has no entry for ${name}`);
    if (!text.includes(editAfter)) throw new Error(`${name} does not contain its edit anchor "${editAfter}"`);
    return { name, group: "file" as const, text, editAfter };
  })
  .sort((a, b) => a.name.localeCompare(b.name));

const edge = (name: string, text: string, editAfter: string | null = null): Fixture => ({
  name,
  group: "edge",
  text,
  editAfter,
});

export const edgeFixtures: Fixture[] = [
  edge("e01-empty", ""),
  edge("e02-no-trailing-newline", "A line without a final newline", "A line"),
  edge("e03-several-trailing-newlines", "Text then three newlines\n\n\n", "Text then"),
  edge("e04-crlf", "First line\r\n\r\nSecond paragraph\r\n- item one\r\n- item two\r\n", "Second"),
  edge("e05-nfd-umlauts", "Gro\u0308ßen und U\u0308bungen (decomposed a, o, u)\n", "Gro\u0308ßen"),
  edge("e06-raw-html", "Text with <b>inline html</b> and a comment <!-- note -->.\n\n<div>\nblock html\n</div>\n", "Text with"),
  edge("e07-trailing-space", "A line with one trailing space \nand a tab\there.\n", "and a tab"),
  edge("e08-blank-lines", "First paragraph\n\n\n\nSecond paragraph after three blank lines\n", "Second paragraph"),
  edge("e09-nbsp", "Non-breaking\u00a0space and a figure\u2007space between words\n", "Non-breaking"),
  edge("e10-tab-list", "- parent\n\t- child indented with a tab\n", "parent"),
];

export const allFixtures: Fixture[] = [...fileFixtures, ...edgeFixtures];
