import { useTheme } from "@/components/theme-provider";
import { Button } from "@/components/ui/button";
import {
  Menu,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "@/components/ui/menu";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { BRAND_LABELS, BRANDS, isBrand, type Brand } from "@/lib/brand";

const LABEL = "Brand colour";

/** A `--brand` fill; `data-brand` makes it show that entry's colour, without it the current one. */
function Swatch({ brand }: { brand?: Brand }) {
  return (
    <span
      aria-hidden="true"
      className="size-3.5 shrink-0 rounded-full bg-brand ring-1 ring-foreground/20"
      data-brand={brand}
    />
  );
}

export function BrandPicker() {
  const { brand, setBrand } = useTheme();

  return (
    <Menu>
      <Tooltip>
        <TooltipTrigger
          render={
            <MenuTrigger
              render={<Button aria-label={LABEL} size="icon-sm" variant="outline" />}
            />
          }
        >
          <Swatch />
        </TooltipTrigger>
        <TooltipPopup>{LABEL}</TooltipPopup>
      </Tooltip>
      <MenuPopup align="end" side="top">
        <MenuRadioGroup
          aria-label={LABEL}
          onValueChange={(value: string) => {
            if (isBrand(value)) setBrand(value);
          }}
          value={brand}
        >
          {BRANDS.map((name) => (
            <MenuRadioItem closeOnClick key={name} value={name}>
              <span className="flex items-center gap-2">
                <Swatch brand={name} />
                {BRAND_LABELS[name]}
              </span>
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuPopup>
    </Menu>
  );
}
