// The status badge, the select and the panel are sized by the stylesheet; with it the sidebar is
// hidden below the `md` breakpoint, so the tests run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { applyBrand, BRANDS } from "@/lib/brand";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, workflow } from "@/test/mock-core";
import { expectNeverShown } from "@/test/toast-absence";
import { clipSearchText, MAX_SEARCH_TEXT_CHARS } from "./search-params";
import { SEARCH_PAGE_SIZE } from "./use-search";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";

/** A shell with the projects `p1` and `p2`, one workflow of two statuses and the given items. */
function seed(...items: ReturnType<typeof node>[]): Shell {
  const shell = installMockCore();
  for (const [id, key, title] of [
    ["p1", "KEEL", "Keel"],
    ["p2", "WEB", "Website"],
  ] as const) {
    const project = node(id, "project", key, title);
    project.workflow = "w1";
    shell.state.projects.push(project);
  }
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    ]),
  );
  shell.state.items.push(...items);
  return shell;
}

function task(id: string, key: string, title: string, status = TODO) {
  const item = node(id, "task", key, title);
  item.status = status;
  return item;
}

/** `count` tasks of project `p1` whose titles all begin with `Storage`. */
function storageTasks(count: number) {
  return Array.from({ length: count }, (_, index) =>
    task(`i${index + 1}`, `KEEL-${index + 1}`, `Storage ${index + 1}`),
  );
}

const searches = (shell: Shell) =>
  shell
    .callsOf("core_query:search")
    .map((call) => (call.payload as { query: Record<string, unknown> }).query);

const box = () => page.getByRole("searchbox", { name: "Search items", exact: true });
const rowOf = (key: string) => page.getByRole("row", { name: new RegExp(key) });

function scroller() {
  const element = document.querySelector<HTMLElement>("[data-testid=search-scroller]");
  if (!element) throw new Error("the results are not shown");
  return element;
}

const bodyRows = () => document.querySelectorAll("[data-testid=search-scroller] [role=row]");

const KIND_ONLY = {
  type: "and",
  value: [{ type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } }],
};

beforeEach(async () => {
  await page.viewport(1024, 768);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  document.documentElement.classList.remove("dark");
  document.documentElement.removeAttribute("data-brand");
  document.documentElement.removeAttribute("style");
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the route", () => {
  it("is reached from the sidebar's Search link", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    const { router } = await renderApp("/");
    await page.getByRole("link", { name: "Search", exact: true }).click();
    await expect.element(box()).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/search");
    await userEvent.type(box(), "stor");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    expect(searches(shell)).toHaveLength(1);
  });
});

describe("typing", () => {
  it("sends exactly one search once the typing has rested, with the text as typed", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Other"));
    const { router } = await renderApp("/search");
    await userEvent.type(box(), "Stor ");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();

    expect(searches(shell)).toEqual([{ type: "search", text: "Stor ", filter: KIND_ONLY, page: { limit: SEARCH_PAGE_SIZE, offset: 0 } }]);
    expect(router.state.location.search).toMatchObject({ q: "Stor " });
  });

  it("starts from the text in the URL and shows its matches", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Other"));
    await renderApp("/search?q=stor");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(box()).toHaveValue("stor");
    expect(bodyRows()).toHaveLength(1);
    expect(searches(shell)).toHaveLength(1);
  });

  it("replaces the text when the address changes to another one", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Other"));
    const { router } = await renderApp("/search?q=stor");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await router.navigate({ to: "/search", search: { q: "oth" } });
    await expect.element(box()).toHaveValue("oth");
    await expect.element(rowOf("KEEL-2")).toBeInTheDocument();
    await expect.element(rowOf("KEEL-1")).not.toBeInTheDocument();
  });

  it("never shows an answer for older text in place of a newer one", async () => {
    const shell = seed(task("i1", "KEEL-1", "Alpha"), task("i2", "KEEL-2", "Beta"));
    let releaseAlpha = () => {};
    let releaseBeta = () => {};
    shell.state.gates.set(
      "core_query:search",
      new Promise<void>((resolve) => {
        releaseAlpha = resolve;
      }),
    );
    const { router } = await renderApp("/search?q=alpha");
    await expect.poll(() => searches(shell)).toHaveLength(1);

    shell.state.gates.set(
      "core_query:search",
      new Promise<void>((resolve) => {
        releaseBeta = resolve;
      }),
    );
    await router.navigate({ to: "/search", search: { q: "beta" } });
    await expect.poll(() => searches(shell)).toHaveLength(2);

    // The answer for the newer text arrives first, the older one after it.
    releaseBeta();
    await expect.element(rowOf("KEEL-2")).toBeInTheDocument();
    releaseAlpha();
    // The older answer is only now on its way to the page: watch for its row.
    await expectNeverShown(rowOf("KEEL-1"));
    expect(bodyRows()).toHaveLength(1);
    await expect.element(rowOf("KEEL-2")).toBeInTheDocument();
  });
});

describe("the text limit", () => {
  it("cuts a text of more than 256 characters, with a notice, and searches the cut text", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    await renderApp("/search");
    await box().fill(`${"a".repeat(300)}`);
    await expect.element(page.getByText(/limited to 256 characters/)).toBeInTheDocument();
    await expect.element(box()).toHaveValue("a".repeat(MAX_SEARCH_TEXT_CHARS));

    await expect.poll(() => searches(shell)).toHaveLength(1);
    expect(searches(shell)[0]?.text).toBe("a".repeat(MAX_SEARCH_TEXT_CHARS));
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();
  });

  it("does not cut a character in half, and counts characters as the core does", async () => {
    seed();
    await renderApp("/search");
    const text = `${"a".repeat(MAX_SEARCH_TEXT_CHARS - 1)}😀😀`;
    await box().fill(text);
    await expect.element(page.getByText(/limited to 256 characters/)).toBeInTheDocument();
    await expect.element(box()).toHaveValue(`${"a".repeat(MAX_SEARCH_TEXT_CHARS - 1)}😀`);
  });

  it("has no notice for a text that fits", async () => {
    seed();
    await renderApp("/search");
    await box().fill("a".repeat(MAX_SEARCH_TEXT_CHARS));
    await expect.element(box()).toHaveValue("a".repeat(MAX_SEARCH_TEXT_CHARS));
    await expect.element(page.getByText(/limited to 256 characters/)).not.toBeInTheDocument();
  });

  it("cuts a text that comes from the address", async () => {
    const shell = seed();
    await renderApp(`/search?q=${"b".repeat(400)}`);
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();
    expect(searches(shell)[0]?.text).toBe("b".repeat(MAX_SEARCH_TEXT_CHARS));
  });

  it("clips by characters, whatever their length in UTF-16 units", () => {
    expect(clipSearchText("abc")).toBe("abc");
    expect(clipSearchText("a".repeat(256))).toBe("a".repeat(256));
    expect(clipSearchText("a".repeat(257))).toBe("a".repeat(256));
    expect(clipSearchText(`${"😀".repeat(256)}x`)).toBe("😀".repeat(256));
    expect(clipSearchText("😀".repeat(255) + "ä😀")).toBe("😀".repeat(255) + "ä");
  });
});

describe("the states", () => {
  it("shows the hint for an empty query and asks for nothing", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    await renderApp("/search");
    await expect.element(page.getByText("Search the workspace", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(/Every word must match, and words match by prefix/)).toBeInTheDocument();
    expect(shell.callsOf("core_query:search")).toHaveLength(0);
  });

  it("treats a query of only whitespace as empty", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    await renderApp("/search?q=%20%20");
    await expect.element(page.getByText("Search the workspace", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(/Every word must match/)).toBeInTheDocument();
    expect(shell.callsOf("core_query:search")).toHaveLength(0);
  });

  it("goes back to the hint when the text is cleared", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    await renderApp("/search?q=stor");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await box().fill("");
    await expect.element(page.getByText("Search the workspace", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_query:search")).toHaveLength(1);
  });

  it("shows a loading state while the core searches", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    let release = () => {};
    shell.state.gates.set(
      "core_query:search",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/search?q=stor");
    await expect.element(page.getByRole("status", { name: "Searching" })).toBeInTheDocument();
    release();
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Searching" })).not.toBeInTheDocument();
  });

  it("says nothing was found when nothing matches", async () => {
    seed(task("i1", "KEEL-1", "Storage"));
    await renderApp("/search?q=zzz");
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();
  });

  it("shows a failed search as an error with a retry, never as nothing found", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    shell.state.failNext.set("core_query:search", refuse({ kind: "storage", message: "the index is gone" }));
    await renderApp("/search?q=stor");
    await expect.element(page.getByText("The search failed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the index is gone", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Nothing found", { exact: true })).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(page.getByText("The search failed", { exact: true })).not.toBeInTheDocument();
  });

  it("shows a failed refresh of an empty result as an error with a retry, never as nothing found", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    const { client } = await renderApp("/search?q=zzz");
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();

    shell.state.failNext.set("core_query:search", refuse({ kind: "storage", message: "the index is gone" }));
    await client.invalidateQueries({ queryKey: [CORE_QUERY_KEY] });
    await expect.element(page.getByText("The search failed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the index is gone", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Nothing found", { exact: true })).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("The search failed", { exact: true })).not.toBeInTheDocument();
  });

  it("shows the core's refusal of a text, as the core words it", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage"));
    await renderApp(`/search?q=${Array.from({ length: 17 }, (_, index) => `w${index}`).join("+")}`);
    await expect.element(page.getByText("The search failed", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("invalid: the search text has more than 16 terms", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("Nothing found", { exact: true })).not.toBeInTheDocument();
    expect(searches(shell)).toHaveLength(1);
  });
});

describe("the results", () => {
  it("show key, title, project and the status the core says the row is shown with", async () => {
    const shell = seed(
      task("i1", "KEEL-1", "Storage layer"),
      task("i2", "WEB-1", "Storage page", "deleted-status"),
    );
    shell.state.itemProjects.set("i2", "p2");
    shell.state.shownStatus.set("i2", DOING);
    await renderApp("/search?q=storage");

    const first = rowOf("KEEL-1");
    await expect.element(first).toBeInTheDocument();
    await expect.element(first.getByText("KEEL-1", { exact: true })).toBeInTheDocument();
    await expect.element(first.getByRole("button", { name: "Storage layer" })).toBeInTheDocument();
    await expect.element(first.getByText("Keel", { exact: true })).toBeInTheDocument();
    await expect.element(first.getByRole("img", { name: "To do", exact: true })).toBeInTheDocument();

    const second = rowOf("WEB-1");
    await expect.element(second.getByText("Website", { exact: true })).toBeInTheDocument();
    await expect.element(second.getByRole("img", { name: "In progress", exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(2);
  });

  it("open the panel of the item on a click, for an item of any project, and keep the search", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "WEB-1", "Storage page"));
    shell.state.itemProjects.set("i2", "p2");
    const { router } = await renderApp("/search?q=storage&project=p2");
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
    await expect.element(rowOf("KEEL-1")).not.toBeInTheDocument();

    await rowOf("WEB-1").click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Storage page");
    expect(router.state.location.pathname).toBe("/search");
    expect(router.state.location.search).toEqual({ q: "storage", project: "p2", item: "i2" });

    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    expect(router.state.location.search).toEqual({ q: "storage", project: "p2" });
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
  });

  it("open the panel from the keyboard through the title", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    const { router } = await renderApp("/search?q=storage");
    const title = page.getByRole("button", { name: "Storage layer" });
    await expect.element(title).toBeInTheDocument();
    (title.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
  });

  it("show the new title once the item changed", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=storage");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();

    const item = shell.state.items[0];
    if (!item) throw new Error("no item");
    item.title = "Storage engine";
    await shell.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(page.getByRole("button", { name: "Storage engine" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Storage layer" })).not.toBeInTheDocument();
  });
});

const rect = (element: Element) => element.getBoundingClientRect();

/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

/** Any CSS colour the browser can compute, as opaque sRGB. */
function toRgb(css: string): number[] {
  const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("no canvas");
  ctx.fillStyle = css;
  ctx.fillRect(0, 0, 1, 1);
  return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3);
}

function contrast(a: string, b: string): number {
  const luminance = (rgb: number[]) => {
    const [r = 0, g = 0, bl = 0] = rgb.map((channel) => {
      const c = channel / 255;
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [light = 0, dark = 0] = [luminance(toRgb(a)), luminance(toRgb(b))].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

describe("the row pattern", () => {
  it("lists the matches as 32 px rows with a hairline, under a 40 px toolbar that holds the controls and the count", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Storage page"));
    await renderApp("/search?q=storage");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    expect(document.querySelector("table")).toBeNull();
    const rows = [...bodyRows()];
    expect(rows).toHaveLength(2);
    for (const row of rows) {
      expect(rect(row).height).toBe(32);
      expect(getComputedStyle(row).borderBottomWidth).toBe("1px");
    }

    const toolbar = document.querySelector("[data-slot=toolbar]");
    if (!toolbar) throw new Error("no toolbar");
    expect(rect(toolbar).height).toBe(40);
    expect(toolbar.contains(box().element())).toBe(true);
    expect(toolbar.contains(page.getByRole("combobox", { name: "Project" }).element())).toBe(true);
    await expect.element(page.getByText("2 of 2", { exact: true })).toBeInTheDocument();
    expect(toolbar.contains(page.getByText("2 of 2", { exact: true }).element())).toBe(true);
    // The results fill the pane below the toolbar, without a height of their own.
    expect(rect(scroller()).top).toBeGreaterThanOrEqual(rect(toolbar).bottom);
    expect(rect(scroller()).bottom).toBeLessThanOrEqual(window.innerHeight);
    expect(scroller().style.maxHeight).toBe("");
  });

  it("shows the status as a mark that carries its name, the kind as an icon and the key, with no badge", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=storage");
    const row = rowOf("KEEL-1");
    await expect.element(row.getByRole("img", { name: "To do", exact: true })).toBeInTheDocument();
    await expect.element(row.getByRole("img", { name: "Task", exact: true })).toBeInTheDocument();
    expect(row.element().querySelector("[data-slot=status-mark]")).not.toBeNull();
    expect(row.element().querySelector("[data-slot=item-key]")?.textContent).toBe("KEEL-1");
    expect(row.element().querySelector("[data-slot=badge]")).toBeNull();
  });

  it("names the project of a match only while the search spans projects", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "WEB-1", "Storage page"));
    shell.state.itemProjects.set("i2", "p2");
    await renderApp("/search?q=storage");
    await expect.element(rowOf("WEB-1").getByText("Website", { exact: true })).toBeInTheDocument();

    await page.getByRole("combobox", { name: "Project", exact: true }).click();
    await page.getByRole("option", { name: "Website", exact: true }).click();
    await expect.element(rowOf("KEEL-1")).not.toBeInTheDocument();
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
    expect(rowOf("WEB-1").getByText("Website", { exact: true }).elements()).toEqual([]);
  });

  it("marks the words the core matched in the title with --brand-subtle behind them, and the button keeps the whole title as its name", async () => {
    seed(task("i1", "KEEL-1", "Storage layer and the stor engine"));
    await renderApp("/search?q=stor+LAY");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    const marks = [...document.querySelectorAll("[data-testid=search-scroller] mark")];
    expect(marks.map((mark) => mark.textContent)).toEqual(["Storage", "layer", "stor"]);
    expect(getComputedStyle(marks[0] as Element).backgroundColor).toBe(tokenColor("brand-subtle"));
    await expect
      .element(page.getByRole("button", { name: "Storage layer and the stor engine", exact: true }))
      .toBeInTheDocument();
  });

  it("shows the excerpt of a match in the description as a second line in Small, muted, with the match marked, and keeps a title match to one line", async () => {
    const shell = seed(
      task("i1", "KEEL-1", "Plain title"),
      task("i2", "KEEL-2", "Budget review"),
    );
    shell.state.descriptions.set("i1", "The retry budget is three attempts");
    await renderApp("/search?q=budget");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(rowOf("KEEL-2")).toBeInTheDocument();

    const [first, second] = [...bodyRows()] as HTMLElement[];
    const withExcerpt = first?.textContent?.includes("KEEL-1") ? first : second;
    const titleOnly = first?.textContent?.includes("KEEL-1") ? second : first;
    if (!withExcerpt || !titleOnly) throw new Error("two rows were expected");

    const line = withExcerpt.querySelector<HTMLElement>("[data-slot=search-excerpt]");
    if (!line) throw new Error("the description match has no excerpt line");
    expect(line.textContent).toBe("The retry budget is three attempts");
    expect([...line.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["budget"]);
    expect(getComputedStyle(line).fontSize).toBe("12px");
    expect(getComputedStyle(line).color).toBe(tokenColor("muted-foreground"));
    expect(getComputedStyle(line.querySelector("mark") as Element).backgroundColor).toBe(
      tokenColor("brand-subtle"),
    );
    // The title has no mark: the match is in the description.
    expect(withExcerpt.querySelectorAll("button mark")).toHaveLength(0);
    expect(rect(withExcerpt).height).toBeGreaterThan(32);
    expect(rect(line).top).toBeGreaterThanOrEqual(rect(withExcerpt.querySelector("button") as Element).bottom);

    expect(titleOnly.querySelector("[data-slot=search-excerpt]")).toBeNull();
    expect(rect(titleOnly).height).toBe(32);
    expect([...titleOnly.querySelectorAll("button mark")].map((mark) => mark.textContent)).toEqual(["Budget"]);
  });

  it("marks title and description with the ranges of the core after text that is not ASCII", async () => {
    // The core's ranges count UTF-16 code units; the emoji is two of them.
    const shell = seed(task("i1", "KEEL-1", "é😀ßß Über marker"));
    shell.state.descriptions.set("i1", "Größe é😀 wide; the 😀😀 needle sits here");
    await renderApp(`/search?q=${encodeURIComponent("über needle")}`);
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    const marks = (selector: string) =>
      [...document.querySelectorAll(`[data-testid=search-scroller] ${selector}`)].map(
        (mark) => mark.textContent,
      );
    expect(marks("button mark")).toEqual(["Über"]);
    expect(marks("[data-slot=search-excerpt] mark")).toEqual(["needle"]);
  });

  it("keeps the marked text at 4.5:1 in light and dark, in every brand colour", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=stor");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    const mark = document.querySelector("[data-testid=search-scroller] mark");
    if (!mark) throw new Error("nothing is marked");
    const failures: string[] = [];
    for (const theme of ["light", "dark"]) {
      document.documentElement.classList.toggle("dark", theme === "dark");
      for (const brand of BRANDS) {
        applyBrand(brand);
        const style = getComputedStyle(mark);
        const ratio = contrast(style.color, style.backgroundColor);
        if (ratio < 4.5) failures.push(`${theme} ${brand}: ${ratio.toFixed(2)}:1`);
      }
    }
    expect(failures).toEqual([]);
  });

  it("shows the row whose item is open as selected, with --brand-subtle behind it", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Storage page"));
    await renderApp("/search?q=storage&item=i2");
    // The open panel makes the page behind it inert, so the rows are found in the document.
    await expect.poll(() => bodyRows().length).toBe(2);
    const rowWith = (key: string) =>
      [...bodyRows()].find((row) => row.textContent?.includes(key)) as HTMLElement;
    const first = rowWith("KEEL-1");
    const second = rowWith("KEEL-2");
    expect(second.getAttribute("aria-selected")).toBe("true");
    expect(first.getAttribute("aria-selected")).toBeNull();
    expect(getComputedStyle(second).backgroundColor).toBe(tokenColor("brand-subtle"));
    expect(getComputedStyle(first).backgroundColor).not.toBe(tokenColor("brand-subtle"));
  });

  it("shows the keyboard focus of a row's title as an inset brand ring on the row", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=storage");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    const row = rowOf("KEEL-1").element() as HTMLElement;
    expect(getComputedStyle(row).boxShadow).toBe("none");
    // The page is last used from the keyboard, so the focus that follows is a visible one.
    await userEvent.keyboard("{Tab}");
    (row.querySelector("button") as HTMLElement).focus();
    const ring = getComputedStyle(row).boxShadow;
    expect(ring).toContain("inset");
    expect(ring).toContain("2px");
  });
});

describe("the project scope", () => {
  it("adds a project predicate to the search's filter, and removes it again", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "WEB-1", "Storage page"));
    shell.state.itemProjects.set("i2", "p2");
    const { router } = await renderApp("/search?q=storage");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
    expect(searches(shell).at(-1)?.filter).toEqual(KIND_ONLY);

    await page.getByRole("combobox", { name: "Project", exact: true }).click();
    await page.getByRole("option", { name: "Website", exact: true }).click();
    await expect.element(rowOf("KEEL-1")).not.toBeInTheDocument();
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
    expect(searches(shell).at(-1)).toMatchObject({
      text: "storage",
      filter: {
        type: "and",
        value: [{ type: "predicate", value: { type: "project", projects: ["p2"] } }, KIND_ONLY.value[0]],
      },
      page: { limit: SEARCH_PAGE_SIZE, offset: 0 },
    });
    expect(router.state.location.search).toMatchObject({ q: "storage", project: "p2" });

    await page.getByRole("combobox", { name: "Project", exact: true }).click();
    await page.getByRole("option", { name: "All projects", exact: true }).click();
    // Both answers are cached under their own query, so the first one is shown again as it was.
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(rowOf("WEB-1")).toBeInTheDocument();
    expect(router.state.location.search.project).toBeUndefined();
    expect(searches(shell)).toHaveLength(2);
  });

  it("is read from the address, and limits the search to that project", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=storage&project=p2");
    await expect.element(page.getByRole("combobox", { name: "Project" })).toHaveTextContent("Website");
    await expect.element(page.getByText("Nothing found", { exact: true })).toBeInTheDocument();
    expect(searches(shell)).toHaveLength(1);
  });

  it("ignores a project that is not there", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await renderApp("/search?q=storage&project=gone");
    await expect.element(rowOf("KEEL-1")).toBeInTheDocument();
    await expect.element(page.getByRole("combobox", { name: "Project" })).toHaveTextContent("All projects");
    expect(searches(shell).at(-1)?.filter).toEqual(KIND_ONLY);
  });
});

describe("paging", () => {
  it("asks for the next page at the end of the loaded results and appends it", async () => {
    const shell = seed(...storageTasks(120));
    await renderApp("/search?q=storage");
    await expect.element(page.getByText("50 of 120", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(50);
    expect(searches(shell)).toHaveLength(1);

    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("100 of 120", { exact: true })).toBeInTheDocument();
    expect(searches(shell).at(-1)?.page).toEqual({ limit: SEARCH_PAGE_SIZE, offset: 50 });

    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("120 of 120", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(120);
    expect(new Set([...bodyRows()].map((row) => row.textContent)).size).toBe(120);
    expect(searches(shell).map((query) => (query.page as { offset: number }).offset)).toEqual([0, 50, 100]);
  });

  it("starts again at the first page when the text changes", async () => {
    const shell = seed(...storageTasks(120));
    const { router } = await renderApp("/search?q=storage");
    await expect.element(page.getByText("50 of 120", { exact: true })).toBeInTheDocument();
    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("100 of 120", { exact: true })).toBeInTheDocument();

    // The same matches for another text: the loaded pages are not carried over.
    await router.navigate({ to: "/search", search: { q: "storage " } });
    await expect.element(page.getByText("50 of 120", { exact: true })).toBeInTheDocument();
    expect(searches(shell).at(-1)).toMatchObject({ text: "storage ", page: { offset: 0 } });
    expect(bodyRows()).toHaveLength(50);
  });

  it("offers a retry when the next page cannot be loaded, and keeps the results", async () => {
    const shell = seed(...storageTasks(120));
    await renderApp("/search?q=storage");
    await expect.element(page.getByText("50 of 120", { exact: true })).toBeInTheDocument();

    shell.state.failNext.set("core_query:search", refuse({ kind: "storage", message: "the disk is gone" }));
    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("The next results could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the disk is gone", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(50);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByText("100 of 120", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("The next results could not be loaded", { exact: true }))
      .not.toBeInTheDocument();
  });

  it("does not cancel a refresh that starts before the retry of a failed next page is pressed", async () => {
    const shell = seed(...storageTasks(120));
    const { client } = await renderApp("/search?q=storage");
    await expect.element(page.getByText("50 of 120", { exact: true })).toBeInTheDocument();
    shell.state.failNext.set("core_query:search", refuse({ kind: "storage", message: "the disk is gone" }));
    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("The next results could not be loaded", { exact: true })).toBeInTheDocument();
    const retry = page.getByRole("button", { name: "Try again" }).element() as HTMLElement;

    // A refresh starts and is held open; the retry is pressed before the results draw that.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:search",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    shell.state.items.shift();
    void client.invalidateQueries();
    retry.click();
    release();

    await expect.element(rowOf("KEEL-1\\b")).not.toBeInTheDocument();
    await expect.element(rowOf("KEEL-2\\b")).toBeInTheDocument();
  });
});
