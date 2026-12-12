import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import {
  Combobox,
  ComboboxChip,
  ComboboxChips,
} from "@/components/ui/combobox";

afterEach(cleanup);

function renderChip() {
  return render(
    <Combobox defaultValue={["Alpha"]} items={["Alpha", "Beta"]} multiple>
      <ComboboxChips>
        <ComboboxChip
          className="max-w-40"
          removeProps={{ className: "text-red-500" }}
        >
          Alpha
        </ComboboxChip>
      </ComboboxChips>
    </Combobox>,
  );
}

describe("ComboboxChip", () => {
  it("keeps its default classes next to a caller's className", async () => {
    await renderChip();
    const chip = page.getByText("Alpha").element().closest("[data-slot=combobox-chip]");
    expect(chip?.classList.contains("max-w-40")).toBe(true);
    expect(chip?.classList.contains("bg-accent")).toBe(true);
    expect(chip?.classList.contains("flex")).toBe(true);
  });

  it("keeps the remove button's default classes next to a caller's className", async () => {
    await renderChip();
    const remove = document.querySelector("[data-slot=combobox-chip-remove]");
    expect(remove?.classList.contains("text-red-500")).toBe(true);
    expect(remove?.classList.contains("shrink-0")).toBe(true);
    expect(remove?.classList.contains("cursor-pointer")).toBe(true);
  });
});
