import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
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

afterEach(async () => {
  await cleanup();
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
  it("toggles from the trigger and from Ctrl+B and writes no cookie", async () => {
    await renderSidebar();
    expect(sidebarState()).toBe("expanded");

    await page.getByRole("button", { name: "Toggle Sidebar" }).click();
    expect(sidebarState()).toBe("collapsed");

    await userEvent.keyboard("{Control>}b{/Control}");
    expect(sidebarState()).toBe("expanded");
    expect(document.cookie).toBe("");
  });
});

describe("Sidebar container", () => {
  function container(): HTMLElement {
    return document.querySelector("[data-slot=sidebar-container]") as HTMLElement;
  }

  it("is inert when an offcanvas sidebar is collapsed", async () => {
    await renderSidebar({ defaultOpen: false, collapsible: "offcanvas" });
    expect(container().hasAttribute("inert")).toBe(true);
  });

  it("is operable when an offcanvas sidebar is expanded", async () => {
    await renderSidebar({ defaultOpen: true, collapsible: "offcanvas" });
    expect(container().hasAttribute("inert")).toBe(false);
  });

  it("is operable when an icon sidebar is collapsed", async () => {
    await renderSidebar({ defaultOpen: false, collapsible: "icon" });
    expect(container().hasAttribute("inert")).toBe(false);
  });

  it("keeps the trigger operable and toggles inert with the state", async () => {
    await renderSidebar({ collapsible: "offcanvas" });
    const trigger = page.getByRole("button", { name: "Toggle Sidebar" });

    await trigger.click();
    expect(container().hasAttribute("inert")).toBe(true);
    expect(trigger.element().closest("[inert]")).toBeNull();

    await trigger.click();
    expect(container().hasAttribute("inert")).toBe(false);
  });
});
