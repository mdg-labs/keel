import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import "@/styles/globals.css";
import type { Condition } from "./ast";
import { useHiddenNotice } from "./hidden-notice";

const CONDITIONS: Condition[] = [{ field: "title", contains: "x" }];

type Check = { title: string; answer: (visibleId: string | null) => void };

/** Answers each visibility check by hand: `answer` gives the item that is among the matches, or none. */
function holdChecks(): Check[] {
  const checks: Check[] = [];
  mockIPC((command, payload) => {
    if (command !== "core_query") return null;
    const { query } = payload as {
      query: { filter: { value: { value?: { type?: string; value?: string } }[] } };
    };
    const title = query.filter.value
      .map((part) => part.value)
      .find((value) => value?.type === "title")?.value;
    return new Promise((resolve) => {
      checks.push({
        title: title ?? "",
        answer: (visibleId) =>
          resolve({
            type: "items",
            value: {
              rows: visibleId === null ? [] : [{ node: { id: visibleId } }],
              total: visibleId === null ? 0 : 1,
            },
          }),
      });
    });
  });
  return checks;
}

/** Two buttons that each start a check, for an item created under the conditions, and the notice. */
function Harness() {
  const hidden = useHiddenNotice("p1", CONDITIONS, "2026-01-01", () => {});
  return (
    <>
      <button onClick={() => void hidden.onCreated("a", "First")} type="button">
        Check First
      </button>
      <button onClick={() => void hidden.onCreated("b", "Second")} type="button">
        Check Second
      </button>
      {hidden.notice}
    </>
  );
}

async function startChecks(checks: Check[]) {
  await render(<Harness />);
  await page.getByRole("button", { name: "Check First" }).click();
  await page.getByRole("button", { name: "Check Second" }).click();
  await expect.poll(() => checks.length).toBe(2);
}

afterEach(async () => {
  await cleanup();
  clearMocks();
});

describe("the notice for an item the filters hide", () => {
  it("shows what the last check found when an earlier one is answered after it", async () => {
    const checks = holdChecks();
    await startChecks(checks);

    // The later check finds its item shown, and the earlier one, answered after it, does not.
    checks[1]?.answer("b");
    checks[0]?.answer(null);
    await new Promise((resolve) => setTimeout(resolve, 100));
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps the notice of the last check when an earlier one that found its item shown is answered after it", async () => {
    const checks = holdChecks();
    await startChecks(checks);

    checks[1]?.answer(null);
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    checks[0]?.answer("a");
    await new Promise((resolve) => setTimeout(resolve, 100));
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
  });
});
