import "@/styles/globals.css";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import type { ItemRow_Serialize, NodeId, Status_Serialize } from "@/lib/bindings.gen";
import { node } from "@/test/mock-core";
import { SearchResults } from "./search-results";
import type { useSearchPages } from "./use-search";

afterEach(async () => {
  await cleanup();
});

function row(title: string, search: ItemRow_Serialize["search"]): ItemRow_Serialize {
  return { node: node("i1", "task", "KEEL-1", title), shown_status: null, shown_parent: null, project: "p1", search };
}

async function show(
  rows: ItemRow_Serialize[],
  showProject = false,
  statuses: ReadonlyMap<string, Status_Serialize> = new Map(),
) {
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
      projectNames={new Map<NodeId, string>([["p1", "Keel"]])}
      search={search}
      showProject={showProject}
      statuses={statuses}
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

describe("the slots of a result row", () => {
  it("are the status mark, key, kind icon, title and project, in that order, on a 32 px row", async () => {
    const status: Status_Serialize = {
      id: "s1",
      name: "To do",
      category: "todo",
      color: "#6b7280",
      rank: "a",
      tombstone: null,
    };
    const { container } = await show(
      [{ ...row("Storage layer", undefined), shown_status: "s1" }],
      true,
      new Map([["s1", status]]),
    );
    const line = container.querySelector("[data-slot=item-row]");
    expect(line).not.toBeNull();
    const cells = [...(line?.querySelectorAll("[role=cell]") ?? [])];
    expect(cells).toHaveLength(5);
    expect(cells[0]?.querySelector("[data-slot=status-mark]")).not.toBeNull();
    expect(cells[1]?.textContent).toBe("KEEL-1");
    expect(cells[3]?.textContent).toBe("Storage layer");
    expect(cells[4]?.textContent).toBe("Keel");
    expect(cells[2]?.querySelector("svg")).not.toBeNull();
    expect(line?.getBoundingClientRect().height).toBe(32);
  });

  it("end with the title when the search is limited to one project", async () => {
    const { container } = await show([row("Storage layer", undefined)]);
    const cells = container.querySelectorAll("[data-slot=item-row] [role=cell]");
    expect(cells).toHaveLength(4);
    expect(cells[3]?.textContent).toBe("Storage layer");
  });
});
