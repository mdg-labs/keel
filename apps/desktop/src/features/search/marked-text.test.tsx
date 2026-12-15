import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import { MarkedText } from "./marked-text";

afterEach(async () => {
  await cleanup();
});

const marked = (container: Element) => [...container.querySelectorAll("mark")].map((mark) => mark.textContent);

describe("MarkedText", () => {
  it("marks the stretches the core names, counted in UTF-16 code units", async () => {
    // "é😀ßß Über marker": the emoji is two units and four bytes, so "Über" starts at unit 6.
    const text = "é😀ßß Über marker";
    const { container } = await render(
      <MarkedText
        ranges={[
          { start: 6, end: 10 },
          { start: 11, end: 17 },
        ]}
        text={text}
      />,
    );
    expect(marked(container)).toEqual(["Über", "marker"]);
    expect(container.textContent).toBe(text);
  });

  it("marks only what it is given, not the words of any query", async () => {
    const { container } = await render(<MarkedText ranges={[]} text="Storage layer" />);
    expect(marked(container)).toEqual([]);
    expect(container.textContent).toBe("Storage layer");
  });

  it("leaves a range that does not fit the text unmarked and keeps all the text", async () => {
    const { container } = await render(
      <MarkedText
        ranges={[
          { start: 0, end: 3 },
          { start: 2, end: 5 },
          { start: 4, end: 4 },
          { start: 8, end: 40 },
        ]}
        text="abcdefgh"
      />,
    );
    expect(marked(container)).toEqual(["abc"]);
    expect(container.textContent).toBe("abcdefgh");
  });
});
