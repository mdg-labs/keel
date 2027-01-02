import { useQuery } from "@tanstack/react-query";
import { clearMocks } from "@tauri-apps/api/mocks";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { Client } from "@/lib/bindings.gen";
import { useReadOnlyReason } from "@/features/import/read-only-reason";
import { execute, openWorkspace, workspaceInfo as askWorkspaceInfo } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMockCore, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ReadOnlyBanner } from "./read-only-banner";

afterEach(async () => {
  await cleanup();
  clearMocks();
});

async function banner(olderWriter?: Client) {
  installMockCore();
  const { client } = await renderWithCore(<ReadOnlyBanner />);
  client.setQueryData(WORKSPACE_INFO_KEY, { ...workspaceInfo(true), older_writer: olderWriter });
  await expect
    .element(page.getByText("This workspace is read-only", { exact: true }))
    .toBeInTheDocument();
}

const NOTICE = "the newest snapshot doc/snapshot-3.bin is damaged, so changes may be missing";
const SHOWN = "The newest snapshot doc/snapshot-3.bin is damaged, so changes may be missing.";

/** Shows the reason the import and the command palette give, and the one a write is refused with. */
function Refusal() {
  const reason = useReadOnlyReason();
  const info = useQuery({ queryKey: WORKSPACE_INFO_KEY, queryFn: () => askWorkspaceInfo(false) });
  const [refused, setRefused] = useState("");
  return (
    <>
      <p>reason: {reason}</p>
      <p>refused: {refused}</p>
      <button
        disabled={!info.isSuccess}
        onClick={() => {
          execute({ type: "rename_workspace", name: "Changed" }).catch((error: Error) =>
            setRefused(error.message),
          );
        }}
        type="button"
      >
        Rename
      </button>
    </>
  );
}

describe("a write refused because a snapshot is damaged", () => {
  it("is not sent, and gives the damaged snapshot as the reason", async () => {
    const shell = installMockCore({ readOnly: true, damagedSnapshot: NOTICE });
    await renderWithCore(<Refusal />);
    await expect.element(page.getByText(`reason: ${SHOWN}`)).toBeInTheDocument();

    await page.getByRole("button", { name: "Rename" }).click();

    await expect.element(page.getByText(`refused: ${SHOWN}`)).toBeInTheDocument();
    expect(shell.calls.filter((call) => call.command === "core_execute")).toEqual([]);
  });

  it("still gives it as the reason once the workspace has been opened again", async () => {
    installMockCore({ readOnly: true, damagedSnapshot: NOTICE });
    await renderWithCore(<Refusal />);
    await expect.element(page.getByText(`reason: ${SHOWN}`)).toBeInTheDocument();

    await expect(openWorkspace("w1")).resolves.toMatchObject({ damaged_snapshot: NOTICE });
    await page.getByRole("button", { name: "Rename" }).click();

    await expect.element(page.getByText(`refused: ${SHOWN}`)).toBeInTheDocument();
  });
});

describe("ReadOnlyBanner", () => {
  it("names the older Keel that has the workspace open, and no newer one", async () => {
    await banner("mcp");
    await expect
      .element(page.getByText(/An older version of Keel \(the keel-mcp server\) had it open/))
      .toBeInTheDocument();
    await expect.element(page.getByText(/newer version of Keel/)).not.toBeInTheDocument();
  });

  it("says which snapshot is damaged, not that a newer Keel wrote the workspace", async () => {
    installMockCore();
    const { client } = await renderWithCore(<ReadOnlyBanner />);
    client.setQueryData(WORKSPACE_INFO_KEY, { ...workspaceInfo(true), damaged_snapshot: NOTICE });

    await expect.element(page.getByText(SHOWN)).toBeInTheDocument();
    await expect.element(page.getByText(/newer version of Keel/)).not.toBeInTheDocument();
  });

  it("says a newer Keel wrote a workspace that no older one holds", async () => {
    await banner();
    await expect
      .element(page.getByText(/It was written by a newer version of Keel/))
      .toBeInTheDocument();
  });
});
