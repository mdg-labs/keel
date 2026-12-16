import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { SyncedFolder } from "@/lib/bindings.gen";
import { DATA_DIR_HAZARD_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, refuse } from "@/test/mock-core";
import { DISMISSED_SYNC_WARNINGS_KEY } from "./device-state";
import { renderApp } from "./render-app";

const ONE_DRIVE: SyncedFolder = { provider: "one_drive", root: "C:\\Users\\ada\\OneDrive" };
const DROPBOX: SyncedFolder = { provider: "dropbox", root: "D:\\Dropbox" };

const TITLE = "Your data folder is in a synced folder";

beforeEach(async () => {
  // Wide enough for the sidebar, which the stylesheet hides below the `md` breakpoint.
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/** Renders the app once the workspace is open and the check of the data folder has ended. */
async function renderChecked() {
  const app = await renderApp();
  await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  await vi.waitFor(() => {
    expect(app.client.getQueryState(DATA_DIR_HAZARD_KEY)?.fetchStatus).toBe("idle");
    expect(app.client.getQueryState(DATA_DIR_HAZARD_KEY)?.status).not.toBe("pending");
  });
  return app;
}

describe("the synced folder banner", () => {
  it.each([
    ["OneDrive", ONE_DRIVE],
    ["Dropbox", DROPBOX],
  ])("names %s and its folder and says how to move the data", async (name, folder) => {
    const shell = installMockCore();
    shell.state.dataDirHazard = folder;
    await renderApp();
    const banner = page.getByRole("alert");
    await expect.element(banner.getByText(TITLE, { exact: true })).toBeInTheDocument();
    await expect.element(banner.getByText(new RegExp(`your ${name} folder`))).toBeInTheDocument();
    await expect.element(banner.getByText(folder.root, { exact: false })).toBeInTheDocument();
    await expect.element(banner.getByText("KEEL_DATA_DIR", { exact: true })).toBeInTheDocument();
  });

  it("stays dismissed after the app is mounted again, and a different folder shows it again", async () => {
    const shell = installMockCore();
    shell.state.dataDirHazard = ONE_DRIVE;
    await renderApp();
    await page.getByRole("button", { name: "Dismiss", exact: true }).click();
    await expect.element(page.getByText(TITLE, { exact: true })).not.toBeInTheDocument();
    expect(window.localStorage.getItem(DISMISSED_SYNC_WARNINGS_KEY)).toBe(
      JSON.stringify([ONE_DRIVE.root]),
    );

    await cleanup();
    await renderChecked();
    await expect.element(page.getByText(TITLE, { exact: true })).not.toBeInTheDocument();

    await cleanup();
    shell.state.dataDirHazard = DROPBOX;
    await renderApp();
    await expect.element(page.getByText(TITLE, { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(DROPBOX.root, { exact: false })).toBeInTheDocument();
  });

  it("hides the banner for the current run when the browser refuses to store the dismissal", async () => {
    const shell = installMockCore();
    shell.state.dataDirHazard = ONE_DRIVE;
    await renderApp();
    await expect.element(page.getByText(TITLE, { exact: true })).toBeInTheDocument();
    const setItem = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("blocked", "QuotaExceededError");
    });
    await page.getByRole("button", { name: "Dismiss", exact: true }).click();
    expect(setItem).toHaveBeenCalledWith(DISMISSED_SYNC_WARNINGS_KEY, JSON.stringify([ONE_DRIVE.root]));
    await expect.element(page.getByText(TITLE, { exact: true })).not.toBeInTheDocument();
  });

  it("shows nothing while the check is pending, then the banner when it answers", async () => {
    const shell = installMockCore();
    shell.state.dataDirHazard = ONE_DRIVE;
    let release = () => {};
    shell.state.gates.set(
      "data_dir_hazard",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    await expect
      .poll(() => shell.calls.filter((call) => call.command === "data_dir_hazard").length)
      .toBe(1);
    expect(document.querySelector("[data-slot=alert]")).toBeNull();
    release();
    await expect.element(page.getByText(TITLE, { exact: true })).toBeInTheDocument();
  });

  it("shows nothing when the data folder is in no synced folder", async () => {
    installMockCore();
    await renderChecked();
    expect(document.querySelector("[data-slot=alert]")).toBeNull();
  });

  it("shows nothing and logs when the check fails", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const shell = installMockCore();
    shell.state.failNext.set(
      "data_dir_hazard",
      refuse({ kind: "startup", message: "no data folder" }),
    );
    await renderChecked();
    await vi.waitFor(() => {
      expect(error).toHaveBeenCalledWith(
        "Could not check the data folder:",
        expect.objectContaining({ message: "no data folder" }),
      );
    });
    expect(document.querySelector("[data-slot=alert]")).toBeNull();
  });
});
