// The notice, the dialog and Settings → About, in the whole app over a mock of the shell and of the
// updater plugin: no request leaves the test and nothing is downloaded or installed.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";
import { installMockUpdater } from "@/test/mock-updater";

beforeEach(async () => {
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
  installMockCore();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const installButton = () => page.getByRole("button", { name: "Install and restart" });
// A pattern: while a check runs the button's name has its spinner's in it.
const checkButton = () => page.getByRole("button", { name: /Check for updates/ });
const dialog = () => page.getByRole("dialog");
const checks = (calls: string[]) => calls.filter((call) => call === "updater|check").length;

async function openAbout(updater: ReturnType<typeof installMockUpdater>) {
  const app = await renderApp("/settings");
  await expect.element(page.getByRole("region", { name: "About" })).toBeInTheDocument();
  await expect.poll(() => checks(updater.calls)).toBe(1);
  await expect.element(checkButton()).toBeEnabled();
  return app;
}

const about = () => page.getByRole("region", { name: "About" });

describe("the check at start", () => {
  it("does not hold up the workspace, and offers the newer version without downloading it", async () => {
    const updater = installMockUpdater();
    const release = updater.hold("plugin:updater|check");
    const { router } = await renderApp("/");
    // The workspace is drawn while the check is unanswered.
    await expect.element(page.getByRole("button", { name: /Command palette/ })).toBeInTheDocument();
    await expect.poll(() => checks(updater.calls)).toBe(1);
    await expect.element(installButton()).not.toBeInTheDocument();

    release();
    await expect.element(page.getByText("Keel 0.2.0 is available")).toBeInTheDocument();
    await expect.element(installButton()).toBeEnabled();
    await page.getByRole("link", { name: "Release notes" }).click();
    await expect
      .poll(() => updater.opened)
      .toEqual(["https://github.com/mdg-labs/keel/releases/tag/v0.2.0"]);

    await router.navigate({ to: "/settings" });
    await expect
      .element(about().getByText("Keel 0.2.0 is available.", { exact: false }))
      .toBeInTheDocument();
    expect(updater.calls).toEqual(["updater|check", "opener|open_url"]);
  });

  it("says nothing when it fails", async () => {
    const updater = installMockUpdater();
    updater.fail("plugin:updater|check", "error sending request for url (https://github.com/)");
    vi.spyOn(console, "warn").mockImplementation(() => {});
    await openAbout(updater);

    await expect
      .element(about().getByText("when it starts", { exact: false }))
      .toBeInTheDocument();
    await expect.element(page.getByText(/could not be reached/)).not.toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(installButton()).not.toBeInTheDocument();
  });

  it("is not made by a build that does not check for updates", async () => {
    const updater = installMockUpdater({ checksForUpdates: false });
    await renderApp("/settings");

    await expect
      .element(about().getByText("This build of Keel does not check for updates."))
      .toBeInTheDocument();
    await expect.element(checkButton()).toBeDisabled();
    await expect.element(installButton()).not.toBeInTheDocument();
    expect(updater.calls).toEqual([]);
  });
});

describe("Settings → About", () => {
  it("shows the installed version, the check under way and that Keel is up to date", async () => {
    const updater = installMockUpdater();
    updater.latest = null;
    await openAbout(updater);
    await expect.element(about().getByText("Keel 0.1.0")).toBeInTheDocument();

    const release = updater.hold("plugin:updater|check");
    await checkButton().click();
    await expect.element(about().getByText("Checking for updates…")).toBeInTheDocument();
    await expect.element(checkButton()).toBeDisabled();

    release();
    await expect.element(about().getByText("Keel is up to date.")).toBeInTheDocument();
    await expect.element(checkButton()).toBeEnabled();
    expect(checks(updater.calls)).toBe(2);
  });

  it.each([
    [
      "offline",
      "error sending request for url (https://github.com/)",
      "The update server could not be reached. Check your internet connection.",
    ],
    [
      "an endpoint with no release",
      "Could not fetch a valid release JSON from the remote",
      "The update server has no release to offer.",
    ],
  ])("shows why a manual check failed: %s", async (_case, reason, words) => {
    const updater = installMockUpdater();
    updater.latest = null;
    await openAbout(updater);

    updater.fail("plugin:updater|check", reason);
    await checkButton().click();

    await expect.element(about().getByText(words, { exact: false })).toBeInTheDocument();
    await expect.element(about().getByText(reason)).toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(checkButton()).toBeEnabled();
  });
});

describe("Install and restart", () => {
  async function offered(updater: ReturnType<typeof installMockUpdater>) {
    await renderApp("/");
    await expect.element(installButton()).toBeEnabled();
    updater.calls.length = 0;
  }

  it("shows the progress, cannot be dismissed, then closes the workspace, installs and restarts", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    const release = updater.hold("plugin:updater|download");

    await installButton().click();
    await expect.element(dialog()).toHaveAccessibleName("Updating to Keel 0.2.0");
    updater.emit({ event: "Started", data: { contentLength: 45_000_000 } });
    updater.emit({ event: "Progress", data: { chunkLength: 22_500_000 } });
    await expect.element(dialog().getByText("22.5 of 45.0 MB")).toBeInTheDocument();
    await expect
      .element(page.getByRole("progressbar", { name: "Download progress" }))
      .toHaveAttribute("aria-valuenow", "50");
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).toBeInTheDocument();
    expect(updater.calls).toEqual(["updater|download"]);

    const finishInstall = updater.hold("plugin:updater|install");
    release();
    await expect
      .element(dialog().getByText("Installing. Keel restarts in a moment."))
      .toBeInTheDocument();
    await expect
      .poll(() => updater.calls)
      .toEqual(["updater|download", "update_prepare", "updater|install"]);

    finishInstall();
    await expect
      .poll(() => updater.calls)
      .toEqual(["updater|download", "update_prepare", "updater|install", "process|restart"]);
  });

  // What a shortcut would open, looked up at once: a later look could be before it is drawn.
  const opened = (selector: string) => document.querySelector(selector);
  const PALETTE = "[data-slot=command-dialog-popup]";
  const press = (keys: string) => userEvent.keyboard(keys);

  it("lets no shortcut open anything that takes input while it runs", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    const finishDownload = updater.hold("plugin:updater|download");
    const finishInstall = updater.hold("plugin:updater|install");

    await installButton().click();
    await expect.element(dialog()).toBeInTheDocument();
    await press("{Control>}k{/Control}");
    expect(opened(PALETTE)).toBeNull();
    for (const key of ["c", "/", "?"]) await press(key);
    expect(document.querySelectorAll("[role=dialog]")).toHaveLength(1);

    finishDownload();
    await expect
      .element(dialog().getByText("Installing. Keel restarts in a moment."))
      .toBeInTheDocument();
    await press("{Control>}k{/Control}");
    expect(opened(PALETTE)).toBeNull();
    finishInstall();
  });

  it("keeps the sidebar of a narrow window shut while it runs", async () => {
    // The real media queries: the sidebar is a drawer in a window this narrow.
    vi.unstubAllGlobals();
    await page.viewport(600, 800);
    const updater = installMockUpdater();
    await offered(updater);
    updater.hold("plugin:updater|download");

    await installButton().click();
    await expect.element(dialog()).toBeInTheDocument();
    await press("{Control>}b{/Control}");

    expect(opened("[data-mobile=true]")).toBeNull();
  });

  it("gives the shortcuts back once a download has failed", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    updater.fail("plugin:updater|download", "error decoding response body");

    await installButton().click();
    await dialog().getByRole("button", { name: "Close" }).click();
    await expect.element(dialog()).not.toBeInTheDocument();
    await press("{Control>}k{/Control}");

    await expect.element(page.getByRole("dialog", { name: "Command palette" })).toBeInTheDocument();
  });

  it("shows how much has arrived when the size is not known", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    updater.hold("plugin:updater|download");

    await installButton().click();
    await expect.element(dialog()).toBeInTheDocument();
    updater.emit({ event: "Started", data: {} });
    updater.emit({ event: "Progress", data: { chunkLength: 3_000_000 } });

    await expect.element(dialog().getByText("3.0 MB")).toBeInTheDocument();
    await expect.element(page.getByRole("progressbar")).not.toBeInTheDocument();
  });

  it.each([
    [
      "a signature that is refused",
      "The signature verification failed",
      "The update's signature was refused, so nothing was installed.",
    ],
    [
      "a lost connection to an address that carries a signature",
      "error sending request for url (https://example.com/setup.exe?X-Amz-Signature=0)",
      "The update could not be downloaded.",
    ],
  ])("installs nothing after %s", async (_case, reason, words) => {
    const updater = installMockUpdater();
    await offered(updater);
    updater.fail("plugin:updater|download", reason);

    await installButton().click();

    await expect.element(dialog().getByText(words)).toBeInTheDocument();
    await expect.element(dialog().getByText(reason)).toBeInTheDocument();
    expect(updater.calls).toEqual(["updater|download"]);

    // Everything the dialog shows from here until it has faded out still says what failed.
    const shown: string[] = [];
    const observer = new MutationObserver(() => {
      const popup = document.querySelector("[data-slot=dialog-popup]");
      if (popup) shown.push(popup.textContent ?? "");
    });
    observer.observe(document.body, {
      attributes: true,
      characterData: true,
      childList: true,
      subtree: true,
    });
    await dialog().getByRole("button", { name: "Close" }).click();
    await expect.element(dialog()).not.toBeInTheDocument();
    observer.disconnect();
    expect(shown.filter((content) => !content.includes(words))).toEqual([]);
    await expect.element(installButton()).toBeEnabled();
  });

  it("does not install while the workspace cannot be closed, and leaves it open", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    updater.fail("update_prepare", {
      kind: "other",
      message: "a change or an export is still running; the workspace stays open",
    });

    await installButton().click();

    await expect
      .element(dialog().getByText("a change or an export is still running; the workspace stays open"))
      .toBeInTheDocument();
    expect(updater.calls).toEqual(["updater|download", "update_prepare"]);
  });

  it("opens the workspace again when the installer does not start, and checks anew to retry", async () => {
    const updater = installMockUpdater();
    await offered(updater);
    vi.spyOn(console, "error").mockImplementation(() => {});
    updater.fail("plugin:updater|install", "ShellExecuteW failed with code 5");

    await installButton().click();

    await expect
      .element(dialog().getByText("The update could not be installed."))
      .toBeInTheDocument();
    expect(updater.calls).toEqual([
      "updater|download",
      "update_prepare",
      "updater|install",
      "window|show",
      "retry",
    ]);

    updater.calls.length = 0;
    await dialog().getByRole("button", { name: "Try again" }).click();
    await expect
      .poll(() => updater.calls)
      .toEqual([
        "updater|check",
        "updater|download",
        "update_prepare",
        "updater|install",
        "process|restart",
      ]);
  });
});
