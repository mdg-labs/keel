import "@/styles/globals.css";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import type { ItemRow_Serialize, NodeId } from "@/lib/bindings.gen";
import { node } from "@/test/mock-core";
import { SearchResults } from "./search-results";
import type { useSearchPages } from "./use-search";

afterEach(async () => {
  await cleanup();
});

function row(title: string, search: ItemRow_Serialize["search"]): ItemRow_Serialize {
  return { node: node("i1", "task", "KEEL-1", title), shown_status: null, shown_parent: null, project: "p1", search };
}

async function show(rows: ItemRow_Serialize[]) {
  const search = {
    rows,
    total: rows.length,
    hasNextPage: false,
    isFetching: false,
    isFetchingNextPage: false,
    isFetchNextPageError: false,
    isError: false,
    fetchNextPage: vi.fn(),
    refetch: vi.fn(),
  } as unknown as ReturnType<typeof useSearchPages>;
  return render(
    <SearchResults
      onOpenItem={() => {}}
      projectNames={new Map<NodeId, string>()}
      search={search}
      showProject={false}
      statuses={new Map()}
    />,
  );
}

describe("a result row", () => {
  it("shows an ellipsis on the side of the excerpt where the description goes on, and marks the excerpt's own ranges", async () => {
    const { container } = await show([
      row("Title", {
        title: [],
        excerpt: {
          text: "the needle is here",
          ranges: [{ start: 4, end: 10 }],
          cut_before: true,
          cut_after: true,
        },
      }),
    ]);
    const line = container.querySelector("[data-slot=search-excerpt]");
    expect(line?.textContent).toBe("\u2026the needle is here\u2026");
    expect([...(line?.querySelectorAll("mark") ?? [])].map((mark) => mark.textContent)).toEqual(["needle"]);
  });

  it("shows no ellipsis for a whole description, and no second line without an excerpt", async () => {
    const { container } = await show([
      row("Title", {
        title: [{ start: 0, end: 5 }],
        excerpt: { text: "short", ranges: [], cut_before: false, cut_after: false },
      }),
    ]);
    expect(container.querySelector("[data-slot=search-excerpt]")?.textContent).toBe("short");
    await cleanup();
    const second = await show([row("Title", { title: [{ start: 0, end: 5 }], excerpt: null })]);
    expect(second.container.querySelector("[data-slot=search-excerpt]")).toBeNull();
    expect([...second.container.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["Title"]);
  });

  it("shows a row without search facts as the plain title", async () => {
    const { container } = await show([row("Title", undefined)]);
    expect(container.querySelectorAll("mark")).toHaveLength(0);
    expect(container.querySelector("[data-slot=search-excerpt]")).toBeNull();
  });
});
