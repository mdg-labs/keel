/** The palette of docs/design.md section 2.1, in the order the picker lists it. */
export const BRANDS = [
  "teal",
  "graphite",
  "blue",
  "indigo",
  "violet",
  "rose",
  "amber",
  "green",
] as const;

export type Brand = (typeof BRANDS)[number];

export const BRAND_LABELS: Record<Brand, string> = {
  teal: "Keel teal",
  graphite: "Graphite",
  blue: "Blue",
  indigo: "Indigo",
  violet: "Violet",
  rose: "Rose",
  amber: "Amber",
  green: "Green",
};

export const BRAND_STORAGE_KEY = "keel.brand";
export const DEFAULT_BRAND: Brand = "teal";

export function isBrand(value: unknown): value is Brand {
  return BRANDS.includes(value as Brand);
}

/** The stored choice; an unreadable, missing or unknown value falls back to Keel teal. */
export function readStoredBrand(): Brand {
  try {
    const stored = window.localStorage.getItem(BRAND_STORAGE_KEY);
    return isBrand(stored) ? stored : DEFAULT_BRAND;
  } catch {
    return DEFAULT_BRAND;
  }
}

/** Returns false when the choice could not be persisted (storage blocked or full). */
export function storeBrand(brand: Brand): boolean {
  try {
    window.localStorage.setItem(BRAND_STORAGE_KEY, brand);
    return true;
  } catch {
    return false;
  }
}

/** Keel teal is the `:root` token set, so it carries no attribute. */
export function applyBrand(brand: Brand, root: HTMLElement = document.documentElement): void {
  if (brand === DEFAULT_BRAND) {
    root.removeAttribute("data-brand");
  } else {
    root.setAttribute("data-brand", brand);
  }
}
