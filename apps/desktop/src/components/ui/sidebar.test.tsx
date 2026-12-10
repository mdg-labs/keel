import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  Sidebar,
  SidebarContent,
  SidebarProvider,
  SidebarTrigger,
} from "@/components/ui/sidebar";
import { installMatchMedia } from "@/test/match-media";

beforeEach(() => {
  // No query matches, so the viewport counts as desktop.
  installMatchMedia(false);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function renderSidebar(
  props: { defaultOpen?: boolean; collapsible?: "offcanvas" | "icon" | "none" } = {},
) {
  const { defaultOpen, collapsible } = props;
  return render(
    <SidebarProvider defaultOpen={defaultOpen}>
      <Sidebar collapsible={collapsible}>
        <SidebarContent>
          <button type="button">Inside</button>
        </SidebarContent>
      </Sidebar>
      <SidebarTrigger />
    </SidebarProvider>,
  );
}

function sidebarState(): string | null {
  return document.querySelector("[data-slot=sidebar]")?.getAttribute("data-state") ?? null;
}

describe("SidebarProvider", () => {
  it("toggles from the trigger and from Ctrl+B without cookieStore", () => {
    expect("cookieStore" in window).toBe(false);
    renderSidebar();
    expect(sidebarState()).toBe("expanded");

    fireEvent.click(screen.getByRole("button", { name: "Toggle Sidebar" }));
    expect(sidebarState()).toBe("collapsed");

    fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    expect(sidebarState()).toBe("expanded");
  });
});
