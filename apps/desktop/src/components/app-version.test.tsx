import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { AppVersion } from "@/components/app-version";

afterEach(async () => {
  await cleanup();
  clearMocks();
});

describe("AppVersion", () => {
  it("shows the name and version returned by the app_info command", async () => {
    const calls: string[] = [];
    let release = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    mockIPC(async (command) => {
      calls.push(command);
      if (command !== "app_info") throw new Error(`unexpected command ${command}`);
      await gate;
      return { name: "Keel", version: "1.2.3" };
    });
    await render(<AppVersion />);

    await expect
      .element(page.getByRole("status", { name: "Loading app version" }))
      .toBeInTheDocument();
    release();
    await expect.element(page.getByText("Keel 1.2.3")).toBeInTheDocument();
    await expect.element(page.getByRole("status")).not.toBeInTheDocument();
    expect(calls).toEqual(["app_info"]);
  });

  it("shows an error state when the app_info command fails", async () => {
    // Tauri rejects a failed invoke with the error string, not an Error.
    mockIPC(() => Promise.reject("command app_info not found"));
    await render(<AppVersion />);

    const error = page.getByText("Version unavailable");
    await expect.element(error).toBeInTheDocument();
    expect(error.element().getAttribute("title")).toBe("command app_info not found");
    await expect.element(page.getByRole("status")).not.toBeInTheDocument();
  });
});
