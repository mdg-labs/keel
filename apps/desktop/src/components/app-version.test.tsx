import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { AppVersion } from "@/components/app-version";

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("AppVersion", () => {
  it("shows the name and version returned by the app_info command", async () => {
    const calls: string[] = [];
    mockIPC((command) => {
      calls.push(command);
      if (command === "app_info") return { name: "Keel", version: "1.2.3" };
      throw new Error(`unexpected command ${command}`);
    });
    render(<AppVersion />);

    expect(screen.getByRole("status", { name: "Loading app version" })).toBeTruthy();
    expect(await screen.findByText("Keel 1.2.3")).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
    expect(calls).toEqual(["app_info"]);
  });

  it("shows an error state when the app_info command fails", async () => {
    // Tauri rejects a failed invoke with the error string, not an Error.
    mockIPC(() => Promise.reject("command app_info not found"));
    render(<AppVersion />);

    const error = await screen.findByText("Version unavailable");
    expect(error.getAttribute("title")).toBe("command app_info not found");
    expect(screen.queryByRole("status")).toBeNull();
  });
});
