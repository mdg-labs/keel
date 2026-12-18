import { describe, expect, it } from "vitest";
import { changedLines, type Edit, LCS_CELLS, remoteEdits } from "./merge";
import { isCrlfOnly, normalizeBreaks } from "./text";

/** What `local` becomes when the edits are applied, the way an editor applies them (all at once, offsets of `local`). */
function apply(local: string, edits: Edit[]): string {
  let out = "";
  let at = 0;
  for (const edit of edits) {
    expect(edit.from).toBeGreaterThanOrEqual(at);
    out += local.slice(at, edit.from) + edit.insert;
    at = edit.to;
  }
  return out + local.slice(at);
}

const merged = (base: string, local: string, remote: string) => apply(local, remoteEdits(base, local, remote));

type Case = {
  name: string;
  base: string;
  local: string;
  remote: string;
  result: string;
  /** The remote text has the line breaks of the base, so applying it to the base gives it back byte for byte (LF texts always do). */
  plain?: boolean;
};

const CASES: Case[] = [
  {
    name: "a remote change next to a line the user changed is applied, the user's line stays",
    base: "Alpha\nBeta\nGamma",
    local: "Alpha\nBeta!\nGamma",
    remote: "ALPHA\nBeta (r)\nGamma",
    result: "ALPHA\nBeta!\nGamma",
  },
  {
    name: "a line appended by the remote beside an edit of the last line is kept",
    base: "Alpha\nBeta",
    local: "Alpha\nBeta!",
    remote: "Alpha\nBeta\nRemote line",
    result: "Alpha\nBeta!\nRemote line",
  },
  {
    name: "a remote change of the only line and a line the user appended are both there",
    base: "abc",
    local: "abc\nmine",
    remote: "ABC",
    result: "ABC\nmine",
  },
  {
    name: "a remote insertion at the start, with an edit elsewhere",
    base: "a\nb\nc",
    local: "a\nb\nC!",
    remote: "new\na\nb\nc",
    result: "new\na\nb\nC!",
  },
  {
    name: "a remote insertion at the end, with an edit elsewhere",
    base: "a\nb\nc",
    local: "A!\nb\nc",
    remote: "a\nb\nc\nend",
    result: "A!\nb\nc\nend",
  },
  {
    name: "a remote insertion in the middle, with an edit elsewhere",
    base: "a\nb\nc\nd",
    local: "a\nb\nc\nD",
    remote: "a\nb\nx\nc\nd",
    result: "a\nb\nx\nc\nD",
  },
  {
    name: "a remote insertion next to a line the user edited",
    base: "a\nb\nc",
    local: "a\nB!\nc",
    remote: "a\nx\nb\nc",
    result: "a\nx\nB!\nc",
  },
  {
    name: "a remote deletion of an untouched line next to an edited line",
    base: "a\nb\nc\nd",
    local: "a\nb\nC!\nd",
    remote: "a\nc\nd",
    result: "a\nC!\nd",
  },
  {
    name: "a remote deletion of two lines is applied to the one the user did not edit",
    base: "a\nb\nc\nd",
    local: "a\nB\nc\nd",
    remote: "a\nd",
    result: "a\nB\nd",
  },
  {
    name: "a remote deletion of two lines at the start is applied to the one the user did not edit",
    base: "a\nb\nc\nd",
    local: "a\nB\nc\nd",
    remote: "c\nd",
    result: "B\nc\nd",
  },
  {
    name: "a remote deletion of two lines at the start, with an edit below them",
    base: "a\nb\nc\nd",
    local: "a\nb\nc\nD",
    remote: "c\nd",
    result: "c\nD",
  },
  {
    name: "a remote deletion of two lines at the end is applied to the one the user did not edit",
    base: "a\nb\nc\nd",
    local: "a\nb\nC\nd",
    remote: "a\nb",
    result: "a\nb\nC",
  },
  {
    name: "a remote deletion of two lines at the end, with an edit above them",
    base: "a\nb\nc\nd",
    local: "A\nb\nc\nd",
    remote: "a\nb",
    result: "A\nb",
  },
  {
    name: "a remote deletion of three lines leaves the edited one in the middle",
    base: "a\nb\nc\nd\ne",
    local: "a\nb\nC\nd\ne",
    remote: "a\ne",
    result: "a\nC\ne",
  },
  {
    name: "a remote deletion of two lines where the user deleted the first of them",
    base: "a\nb\nc\nd",
    local: "a\nc\nd",
    remote: "a\nd",
    result: "a\nd",
  },
  {
    name: "the same two lines deleted on both sides are deleted once",
    base: "a\nb\nc\nd",
    local: "a\nd",
    remote: "a\nd",
    result: "a\nd",
  },
  {
    name: "a line the user inserted inside a run of remote deletions keeps the run",
    base: "a\nb\nc\nd",
    local: "a\nb\nx\nc\nd",
    remote: "a\nd",
    result: "a\nb\nx\nc\nd",
  },
  {
    name: "a line the remote inserted inside a run the user deleted is not brought back",
    base: "a\nb\nc\nd",
    local: "a\nd",
    remote: "a\nb\nx\nc\nd",
    result: "a\nd",
  },
  {
    name: "a remote deletion of the line the user edited leaves the user's line",
    base: "a\nb\nc",
    local: "a\nB!\nc",
    remote: "a\nc",
    result: "a\nB!\nc",
  },
  {
    name: "a user deletion and a remote edit of another line",
    base: "a\nb\nc",
    local: "a\nc",
    remote: "a\nb\nC!",
    result: "a\nC!",
  },
  {
    name: "the same line changed on both sides stays as the user has it",
    base: "a\nb\nc",
    local: "a\nB1\nc",
    remote: "a\nB2\nc",
    result: "a\nB1\nc",
  },
  {
    name: "two different lines appended at the end are both kept, the user's first",
    base: "a",
    local: "a\nx",
    remote: "a\ny",
    result: "a\nx\ny",
  },
  {
    name: "the same line appended on both sides is there once",
    base: "a",
    local: "a\nx",
    remote: "a\nx",
    result: "a\nx",
  },
  {
    name: "different lines inserted at the same place in the middle are both kept, the user's first",
    base: "a\nb",
    local: "a\nx\nb",
    remote: "a\ny\nb",
    result: "a\nx\ny\nb",
  },
  {
    name: "duplicate lines around the change",
    base: "x\n\nx\n\nx",
    local: "x\n\ntyped\n\nx",
    remote: "x\n\nx\n\nx\n\nremote",
    result: "x\n\ntyped\n\nx\n\nremote",
  },
  {
    name: "an empty base with the same change on both sides keeps the user's",
    base: "",
    local: "typed",
    remote: "remote",
    result: "typed",
  },
  {
    name: "an empty base: a remote line and a line the user typed",
    base: "",
    local: "typed",
    remote: "remote\n",
    result: "remote\ntyped",
  },
  {
    name: "an empty remote text empties the lines the user did not touch",
    base: "a\nb",
    local: "a\nb!",
    remote: "",
    result: "\nb!",
  },
  {
    name: "an empty local text keeps what the user did",
    base: "a\nb",
    local: "",
    remote: "a\nB",
    result: "",
  },
  {
    name: "a remote edit and an edit of the user in a text with a final newline",
    base: "a\nb\n",
    local: "a\nb!\n",
    remote: "A\nb\n",
    result: "A\nb!\n",
  },
  {
    name: "a final newline added by the remote",
    base: "a\nb",
    local: "a\nb!",
    remote: "a\nb\n",
    result: "a\nb!\n",
  },
  {
    name: "a final newline removed by the remote",
    base: "a\nb\n",
    local: "a\nb!\n",
    remote: "a\nb",
    result: "a\nb!",
  },
  {
    name: "a final newline the user removed, with a remote edit above",
    base: "a\n",
    local: "a",
    remote: "A\n",
    result: "A",
  },
  {
    name: "a final newline the user added, with a remote edit above",
    base: "a\nb",
    local: "a\nb\n",
    remote: "A\nb",
    result: "A\nb\n",
  },
  {
    name: "CRLF texts: each kept line keeps its own break",
    base: "a\r\nb\r\nc",
    local: "a\r\nB!\r\nc",
    remote: "A\r\nb\r\nc",
    result: "A\r\nB!\r\nc",
    plain: true,
  },
  {
    name: "CRLF texts: a line brought in has the break it has in the remote text",
    base: "a\r\nb",
    local: "a\r\nb!",
    remote: "a\r\nb\r\nnew",
    result: "a\r\nb!\r\nnew",
    plain: true,
  },
  {
    name: "a CRLF text and a remote line with another break",
    base: "a\r\nb",
    local: "a\r\nb!",
    remote: "a\nb\nnew",
    result: "a\r\nb!\nnew",
  },
  {
    name: "a CRLF text compared by line content, not by its break",
    base: "a\r\nb\r\nc",
    local: "a\r\nb\r\nc!",
    remote: "a\nB\nc",
    result: "a\r\nB\r\nc!",
  },
  {
    name: "several separate remote changes around one of the user",
    base: "# Title\n\nFirst.\n\nSecond.\n\nThird.\n",
    local: "# Title\n\nFirst.\n\nSecond, typed.\n\nThird.\n",
    remote: "# Remote title\n\nFirst.\n\nSecond.\n\nRemote third.\n",
    result: "# Remote title\n\nFirst.\n\nSecond, typed.\n\nRemote third.\n",
  },
];

describe("remoteEdits", () => {
  it.each(CASES)("$name", ({ base, local, remote, result }) => {
    expect(merged(base, local, remote)).toBe(result);
  });

  it.each(CASES)("gives the remote text when nothing was typed: $name", ({ base, remote, plain }) => {
    const result = merged(base, base, remote);
    expect(normalizeBreaks(result)).toBe(normalizeBreaks(remote));
    if (plain) expect(result).toBe(remote);
  });

  it.each(CASES)("gives the typed text when the core did not change: $name", ({ base, local }) => {
    expect(remoteEdits(base, local, base)).toEqual([]);
    expect(merged(base, local, base)).toBe(local);
  });

  it("does not apply a remote change twice when the user typed the same", () => {
    const edits = remoteEdits("a\nb", "a\nB", "a\nB");
    expect(edits).toEqual([]);
  });

  it("gives edits that do not overlap, ordered by position", () => {
    const base = "1\n2\n3\n4\n5\n6\n7";
    const local = "1\n2\n3!\n4\n5\n6\n7!";
    const remote = "one\n2\n3\n4\nfive\n6\n7\n8";
    const edits = remoteEdits(base, local, remote);
    expect(edits.length).toBeGreaterThan(1);
    expect(apply(local, edits)).toBe("one\n2\n3!\n4\nfive\n6\n7!\n8");
  });

  it("is not thrown off by lines that occur many times", () => {
    const base = Array.from({ length: 40 }, () => "x").join("\n");
    const local = base.replace(/^x/, "typed");
    const remote = `${base}\nremote`;
    expect(merged(base, local, remote)).toBe(`${local}\nremote`);
  });

  describe("beyond the size limit", () => {
    const size = Math.ceil(Math.sqrt(LCS_CELLS)) + 10;
    const base = Array.from({ length: size }, (_, i) => `line ${i}`).join("\n");
    const other = Array.from({ length: size }, (_, i) => `other ${i}`).join("\n");

    it("keeps the typed text when the remote text changed everything", () => {
      const local = base.replace("line 1200", "typed");
      expect(merged(base, local, other)).toBe(local);
    });

    it("keeps the typed text, and so overwrites a small remote change, when the user changed everything", () => {
      const remote = base.replace("line 10\n", "remote 10\n");
      expect(merged(base, other, remote)).toBe(other);
    });

    it("still merges small changes of both sides", () => {
      const local = base.replace("line 1200", "typed");
      const remote = base.replace("line 10\n", "remote 10\n");
      expect(merged(base, local, remote)).toBe(local.replace("line 10\n", "remote 10\n"));
    });
  });
});

describe("line endings", () => {
  it("tells a text whose every break is CRLF from the others", () => {
    expect(isCrlfOnly("a\r\nb\r\n")).toBe(true);
    expect(isCrlfOnly("a\nb\n")).toBe(false);
    expect(isCrlfOnly("a\r\nb\n")).toBe(false);
    expect(isCrlfOnly("a\r\nb\rc")).toBe(false);
    expect(isCrlfOnly("no break")).toBe(false);
    expect(isCrlfOnly("")).toBe(false);
  });

  it("writes every break as LF", () => {
    expect(normalizeBreaks("a\r\nb\rc\nd")).toBe("a\nb\nc\nd");
  });
});

describe("changedLines", () => {
  it("counts the larger side of each change, and nothing for equal text", () => {
    expect(changedLines("a\nb", "a\nb")).toBe(0);
    expect(changedLines("a", "a\nX\nY")).toBe(2);
    expect(changedLines("a\nX", "a\nX\nY")).toBe(1);
    expect(changedLines("a\nb\nc", "a\nB\nc")).toBe(1);
    expect(changedLines("a\nb\nc", "a")).toBe(2);
  });

  it("reads \r\n and \n as the same break", () => {
    expect(changedLines("a\r\nb", "a\nb")).toBe(0);
  });
});
