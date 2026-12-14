import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import { Button } from "@/components/ui/button";
import {
  Combobox,
  ComboboxChips,
  ComboboxInput,
  ComboboxPopup,
} from "@/components/ui/combobox";
import { Input } from "@/components/ui/input";
import { InputGroup } from "@/components/ui/input-group";
import {
  NumberField,
  NumberFieldDecrement,
  NumberFieldGroup,
  NumberFieldIncrement,
  NumberFieldInput,
} from "@/components/ui/number-field";
import {
  SegmentedControl,
  SegmentedControlItem,
} from "@/components/ui/segmented-control";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { Toggle } from "@/components/ui/toggle";
import "@/styles/globals.css";

afterEach(async () => {
  await cleanup();
});

/** The theme's radii of docs/design.md section 4, read from `globals.css` as the page computes them. */
function themeRadius(name: "control" | "card" | "popup"): string {
  const probe = document.createElement("div");
  probe.style.borderTopLeftRadius = `var(--radius-${name})`;
  document.body.append(probe);
  const radius = getComputedStyle(probe).borderTopLeftRadius;
  probe.remove();
  return radius;
}

function radiusOf(element: Element | null | undefined): string {
  if (!element) {
    throw new Error("the element is not rendered");
  }
  return getComputedStyle(element).borderTopLeftRadius;
}

function slot(name: string): Element | null {
  return document.querySelector(`[data-slot=${name}]`);
}

describe("the theme radii", () => {
  it("are the guide's 6, 8 and 10 px", () => {
    expect(themeRadius("control")).toBe("6px");
    expect(themeRadius("card")).toBe("8px");
    expect(themeRadius("popup")).toBe("10px");
  });
});

describe("controls take the control radius", () => {
  it("on every button size", async () => {
    await render(
      <>
        {(["default", "xs", "sm", "lg", "icon", "icon-xs", "icon-sm"] as const).map((size) => (
          <Button key={size} size={size}>
            {size}
          </Button>
        ))}
      </>,
    );
    const buttons = [...document.querySelectorAll("[data-slot=button]")];
    expect(buttons).toHaveLength(7);
    for (const button of buttons) {
      expect(radiusOf(button)).toBe(themeRadius("control"));
    }
  });

  it("on a toggle", async () => {
    await render(<Toggle>Bold</Toggle>);
    expect(radiusOf(slot("toggle"))).toBe(themeRadius("control"));
  });

  it("on the items and the indicator of a segmented control", async () => {
    await render(
      <SegmentedControl>
        <SegmentedControlItem>One</SegmentedControlItem>
        <SegmentedControlItem>Two</SegmentedControlItem>
      </SegmentedControl>,
    );
    for (const item of document.querySelectorAll("[data-slot=segmented-control-item]")) {
      expect(radiusOf(item)).toBe(themeRadius("control"));
    }
    expect(radiusOf(slot("segmented-control-indicator"))).toBe(themeRadius("control"));
    expect(radiusOf(slot("segmented-control"))).toBe(themeRadius("card"));
  });
});

describe("inputs take the card radius", () => {
  it("on an input", async () => {
    await render(<Input aria-label="Title" />);
    expect(radiusOf(slot("input-control"))).toBe(themeRadius("card"));
  });

  it("on a textarea", async () => {
    await render(<Textarea aria-label="Description" />);
    expect(radiusOf(slot("textarea-control"))).toBe(themeRadius("card"));
  });

  it("on an input group", async () => {
    await render(
      <InputGroup>
        <Input aria-label="Search" unstyled />
      </InputGroup>,
    );
    expect(radiusOf(slot("input-group"))).toBe(themeRadius("card"));
  });

  it("on a select trigger, while its popup keeps the popup radius", async () => {
    await render(
      <Select defaultOpen defaultValue="a" items={[{ label: "A", value: "a" }]}>
        <SelectTrigger aria-label="Pick">
          <SelectValue />
        </SelectTrigger>
        <SelectPopup>
          <SelectItem value="a">A</SelectItem>
        </SelectPopup>
      </Select>,
    );
    expect(radiusOf(slot("select-trigger"))).toBe(themeRadius("card"));
    expect(radiusOf(slot("select-popup")?.querySelector(":scope > div"))).toBe(
      themeRadius("popup"),
    );
  });

  it("on a combobox input and its multiple-value input, while its popup keeps the popup radius", async () => {
    await render(
      <>
        <Combobox defaultOpen items={["Alpha"]}>
          <ComboboxInput aria-label="Single" />
          <ComboboxPopup>Alpha</ComboboxPopup>
        </Combobox>
        <Combobox items={["Alpha"]} multiple>
          <ComboboxChips aria-label="Multiple" />
        </Combobox>
      </>,
    );
    expect(radiusOf(slot("input-control"))).toBe(themeRadius("card"));
    expect(radiusOf(slot("combobox-chips"))).toBe(themeRadius("card"));
    expect(radiusOf(slot("combobox-popup")?.parentElement)).toBe(themeRadius("popup"));
  });

  it("on a number field and its steppers", async () => {
    await render(
      <NumberField>
        <NumberFieldGroup>
          <NumberFieldDecrement />
          <NumberFieldInput aria-label="Amount" />
          <NumberFieldIncrement />
        </NumberFieldGroup>
      </NumberField>,
    );
    expect(radiusOf(slot("number-field-group"))).toBe(themeRadius("card"));
    const card = Number.parseFloat(themeRadius("card"));
    expect(Number.parseFloat(radiusOf(slot("number-field-decrement")))).toBeLessThan(card);
    expect(Number.parseFloat(radiusOf(slot("number-field-increment")))).toBeLessThan(card);
  });
});

describe("a caller's radius", () => {
  it("replaces the select trigger's", async () => {
    await render(
      <Select defaultValue="a" items={[{ label: "A", value: "a" }]}>
        <SelectTrigger aria-label="Pick" className="rounded-control">
          <SelectValue />
        </SelectTrigger>
      </Select>,
    );
    expect(radiusOf(slot("select-trigger"))).toBe(themeRadius("control"));
  });
});
