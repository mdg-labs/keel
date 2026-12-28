import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { Client } from "@/lib/bindings.gen";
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

describe("ReadOnlyBanner", () => {
  it("names the older Keel that has the workspace open, and no newer one", async () => {
    await banner("mcp");
    await expect
      .element(page.getByText(/An older version of Keel \(the keel-mcp server\) had it open/))
      .toBeInTheDocument();
    await expect.element(page.getByText(/newer version of Keel/)).not.toBeInTheDocument();
  });

  it("says a newer Keel wrote a workspace that no older one holds", async () => {
    await banner();
    await expect
      .element(page.getByText(/It was written by a newer version of Keel/))
      .toBeInTheDocument();
  });
});
