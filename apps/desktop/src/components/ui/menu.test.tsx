import { PencilIcon, Trash2Icon } from "lucide-react";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuPopup,
  ContextMenuRadioGroup,
  ContextMenuRadioItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  Menu,
  MenuCheckboxItem,
  MenuItem,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuShortcut,
  MenuTrigger,
} from "@/components/ui/menu";
import "@/styles/globals.css";

afterEach(async () => {
  await cleanup();
});

const item = (name: string) => page.getByRole("menuitem", { name, exact: true });

function colourOf(element: Element): string {
  return getComputedStyle(element).color;
}

function probe(className: string): string {
  const span = document.createElement("span");
  span.className = className;
  document.body.append(span);
  const colour = getComputedStyle(span).color;
  span.remove();
  return colour;
}

describe("Menu", () => {
  it("has 32 px items with a 14 px muted icon, and a destructive item in the destructive colour", async () => {
    await render(
      <Menu open>
        <MenuTrigger>Open</MenuTrigger>
        <MenuPopup>
          <MenuItem>
            <PencilIcon />
            Rename
          </MenuItem>
          <MenuSeparator />
          <MenuItem variant="destructive">
            <Trash2Icon />
            Delete
          </MenuItem>
        </MenuPopup>
      </Menu>,
    );
    const rename = item("Rename").element() as HTMLElement;
    const remove = item("Delete").element() as HTMLElement;

    await expect.poll(() => Math.round(rename.getBoundingClientRect().height)).toBe(32);
    expect(Math.round(remove.getBoundingClientRect().height)).toBe(32);

    const icon = rename.querySelector("svg") as SVGElement;
    expect(Math.round(icon.getBoundingClientRect().width)).toBe(14);
    expect(colourOf(icon)).toBe(probe("text-muted-foreground"));

    const destructive = probe("text-destructive-foreground");
    expect(colourOf(remove)).toBe(destructive);
    expect(colourOf(remove.querySelector("svg") as SVGElement)).toBe(destructive);

    const separator = document.querySelector("[data-slot=menu-separator]") as HTMLElement;
    expect(separator.getBoundingClientRect().top).toBeGreaterThan(rename.getBoundingClientRect().bottom - 1);
    expect(separator.getBoundingClientRect().bottom).toBeLessThan(remove.getBoundingClientRect().top + 1);
  });

  it("gives the popup the 10 px radius and a 180 ms open transition", async () => {
    await render(
      <Menu open>
        <MenuTrigger>Open</MenuTrigger>
        <MenuPopup>
          <MenuItem>Rename</MenuItem>
        </MenuPopup>
      </Menu>,
    );
    const popup = document.querySelector("[data-slot=menu-popup]") as HTMLElement;
    const style = getComputedStyle(popup);
    expect(style.borderTopLeftRadius).toBe("10px");
    expect(style.transitionDuration.split(",").map((value) => value.trim())).toContain("0.18s");
  });

  it("shows the check of a chosen item at the right of its label", async () => {
    await render(
      <Menu open>
        <MenuTrigger>Open</MenuTrigger>
        <MenuPopup>
          <MenuRadioGroup value="a">
            <MenuRadioItem value="a">
              <PencilIcon />
              Alpha
            </MenuRadioItem>
            <MenuRadioItem value="b">Beta</MenuRadioItem>
          </MenuRadioGroup>
          <MenuCheckboxItem checked>Gamma</MenuCheckboxItem>
        </MenuPopup>
      </Menu>,
    );
    const alpha = page.getByRole("menuitemradio", { name: "Alpha", exact: true }).element() as HTMLElement;
    const gamma = page.getByRole("menuitemcheckbox", { name: "Gamma", exact: true }).element() as HTMLElement;

    await expect.poll(() => Math.round(alpha.getBoundingClientRect().height)).toBe(32);
    for (const chosen of [alpha, gamma]) {
      const label = chosen.querySelector("span") as HTMLElement;
      const check = Array.from(chosen.querySelectorAll("svg")).at(-1) as SVGElement;
      const box = check.getBoundingClientRect();
      expect(Math.round(box.width)).toBe(14);
      expect(box.left).toBeGreaterThanOrEqual(label.getBoundingClientRect().right);
      expect(box.right).toBeGreaterThan(chosen.getBoundingClientRect().right - 16);
    }
    expect(page.getByRole("menuitemradio", { name: "Beta", exact: true }).element().querySelector("svg")).toBeNull();
  });

  it("shows a shortcut as the guide's hint at the right", async () => {
    await render(
      <Menu open>
        <MenuTrigger>Open</MenuTrigger>
        <MenuPopup className="w-64">
          <MenuItem>
            <PencilIcon />
            Undo
            <MenuShortcut>Ctrl+Z</MenuShortcut>
          </MenuItem>
        </MenuPopup>
      </Menu>,
    );
    const undo = item("Undo Ctrl+Z").element() as HTMLElement;
    const hint = undo.querySelector("[data-slot=shortcut-hint]") as HTMLElement;
    expect(hint).not.toBeNull();
    expect(getComputedStyle(hint).fontSize).toBe("11px");
    expect(hint.getBoundingClientRect().right).toBeGreaterThan(undo.getBoundingClientRect().right - 12);
  });
});

describe("ContextMenu", () => {
  it("has the same items, popup radius and shortcut as the menu", async () => {
    await render(
      <ContextMenu>
        <ContextMenuTrigger>Row</ContextMenuTrigger>
        <ContextMenuPopup className="w-64">
          <ContextMenuItem>
            <PencilIcon />
            Rename
            <ContextMenuShortcut>F2</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuRadioGroup value="a">
            <ContextMenuRadioItem value="a">Alpha</ContextMenuRadioItem>
          </ContextMenuRadioGroup>
          <ContextMenuSeparator />
          <ContextMenuItem variant="destructive">
            <Trash2Icon />
            Delete
          </ContextMenuItem>
        </ContextMenuPopup>
      </ContextMenu>,
    );
    await page.getByText("Row").click({ button: "right" });
    const rename = item("Rename F2").element() as HTMLElement;

    await expect.poll(() => Math.round(rename.getBoundingClientRect().height)).toBe(32);
    expect(Math.round((rename.querySelector("svg") as SVGElement).getBoundingClientRect().width)).toBe(14);
    expect(colourOf(rename.querySelector("svg") as SVGElement)).toBe(probe("text-muted-foreground"));
    expect(rename.querySelector("[data-slot=shortcut-hint]")).not.toBeNull();
    expect(colourOf(item("Delete").element())).toBe(probe("text-destructive-foreground"));

    const popup = document.querySelector("[data-slot=context-menu-popup]") as HTMLElement;
    expect(getComputedStyle(popup).borderTopLeftRadius).toBe("10px");
    expect(getComputedStyle(popup).transitionDuration.split(",").map((value) => value.trim())).toContain("0.18s");

    const alpha = page.getByRole("menuitemradio", { name: "Alpha", exact: true }).element() as HTMLElement;
    await expect.poll(() => Math.round(alpha.getBoundingClientRect().height)).toBe(32);
    const label = alpha.querySelector("span") as HTMLElement;
    const check = alpha.querySelector("svg") as SVGElement;
    expect(check.getBoundingClientRect().left).toBeGreaterThanOrEqual(label.getBoundingClientRect().right);
  });
});
