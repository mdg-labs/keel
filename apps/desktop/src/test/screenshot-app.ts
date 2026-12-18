// Renders the whole app on the fixed workspace of `fixtures/workspace.ts`, in one theme, and takes
// a screenshot once it has settled. Every screenshot test of a view goes through this file.
import { clearMocks } from "@tauri-apps/api/mocks";
import type { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { answersDrawn } from "@/test/answers-drawn";
import {
  DESCRIPTIONS,
  SCREENSHOT_NOW,
  seedWorkspace,
} from "@/test/fixtures/workspace";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";
import {
  canMatchScreenshots,
  fontsReady,
  releasePointer,
  SCREENSHOT_SKIP_REASON,
} from "@/test/screenshot";
import { setViewport } from "@/test/viewport";

export type ScreenshotTheme = "light" | "dark";
export const SCREENSHOT_THEMES: readonly ScreenshotTheme[] = ["light", "dark"];

/** Wide enough for the sidebar and for the properties rail of the detail panel (docs/design.md). */
const WIDTH = 1280;
const HEIGHT = 800;

/**
 * Registers the hooks of a screenshot test file: every test is skipped where no baselines exist
 * (ADR-0013), and every test leaves the page, the mock and the clock as it found them.
 */
export function registerScreenshotHooks(): void {
  beforeEach((context) => {
    context.skip(!canMatchScreenshots, SCREENSHOT_SKIP_REASON);
  });

  afterEach(async () => {
    await cleanup();
    clearMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    window.localStorage.clear();
    document.documentElement.classList.remove("dark");
    document.documentElement.removeAttribute("data-brand");
  });
}

/**
 * The core answers the description of an item as an empty text; the screenshots show the ones of
 * the fixtures, which are put into the answer of `get_item` on its way to the app.
 */
function describeItems(): void {
  type Invoke = (command: string, args: unknown, options: unknown) => Promise<unknown>;
  const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  internals.invoke = async (command, args, options) => {
    const answer = await invoke(command, args, options);
    const query = command === "core_query" ? (args as { query: { type: string; id?: string } }).query : null;
    if (query?.type !== "get_item" || query.id === undefined) return answer;
    const found = answer as { value: { description: string } | null };
    if (found.value) found.value.description = DESCRIPTIONS.get(query.id) ?? "";
    return found;
  };
}

/**
 * Renders the app at `path` in `theme` on a frozen clock, with the fixed workspace behind the
 * mock core. The theme is the stored choice, as a user's is. `extend` adds to the fixed
 * workspace before the app reads it, for a screenshot of a state the fixture does not hold.
 */
export async function openForScreenshot(
  path: string,
  theme: ScreenshotTheme,
  size: { width: number; height: number } = { width: WIDTH, height: HEIGHT },
  extend?: (shell: ReturnType<typeof installMockCore>) => void,
) {
  await setViewport(size.width, size.height);
  vi.useFakeTimers({ now: SCREENSHOT_NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
  window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  const shell = installMockCore();
  seedWorkspace(shell);
  extend?.(shell);
  describeItems();
  const rendered = await renderApp(path);
  expect(document.documentElement.classList.contains("dark")).toBe(theme === "dark");
  return { ...rendered, shell };
}

/**
 * Returns once the page shows what was asked for and nothing is still arriving: every request is
 * answered and drawn, no placeholder is left, the fonts are loaded and no field holds the focus,
 * and the pointer is off the page, so no caret, focus ring or hover is in the picture.
 */
export async function settle(client: QueryClient, options: { keepFocus?: boolean } = {}): Promise<void> {
  await answersDrawn(client);
  await fontsReady();
  await vi.waitFor(() => {
    expect(document.querySelector("[data-slot=skeleton]"), "a placeholder is still shown").toBeNull();
    expect(document.fonts.status).toBe("loaded");
  });
  if (!options.keepFocus && document.activeElement instanceof HTMLElement) document.activeElement.blur();
  await releasePointer();
  // Two frames, so that what the last answer changed is painted.
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}

/** Compares the page with the baseline `name`; the name carries the theme. */
export async function expectScreenshot(name: string, theme: ScreenshotTheme): Promise<void> {
  await expect(page).toMatchScreenshot(`${name}-${theme}`);
}
