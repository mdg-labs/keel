import {
  createContext,
  useCallback,
  useContext,
  useLayoutEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { toastManager } from "@/components/ui/toast";
import {
  applyBrand,
  readStoredBrand,
  storeBrand,
  type Brand,
} from "@/lib/brand";
import {
  applyResolvedTheme,
  readStoredTheme,
  resolveTheme,
  storeTheme,
  subscribeToSystemTheme,
  systemPrefersDark,
  type ResolvedTheme,
  type Theme,
} from "@/lib/theme";

type ThemeContextValue = {
  theme: Theme;
  resolvedTheme: ResolvedTheme;
  /** Applies the theme and persists it; warns with a toast when persisting fails. */
  setTheme: (theme: Theme) => void;
  brand: Brand;
  /** Applies the brand colour and persists it; warns with a toast when persisting fails. */
  setBrand: (brand: Brand) => void;
};

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setThemeState] = useState<Theme>(readStoredTheme);
  const [brand, setBrandState] = useState<Brand>(readStoredBrand);
  const prefersDark = useSyncExternalStore(
    subscribeToSystemTheme,
    systemPrefersDark,
    () => false,
  );
  const resolvedTheme = resolveTheme(theme, prefersDark);

  useLayoutEffect(() => {
    applyResolvedTheme(resolvedTheme);
  }, [resolvedTheme]);

  useLayoutEffect(() => {
    applyBrand(brand);
  }, [brand]);

  const setTheme = useCallback((next: Theme) => {
    setThemeState(next);
    if (!storeTheme(next)) {
      toastManager.add({
        type: "warning",
        title: "Theme not saved",
        description: "The theme applies now but resets when Keel restarts.",
      });
    }
  }, []);

  const setBrand = useCallback((next: Brand) => {
    setBrandState(next);
    if (!storeBrand(next)) {
      toastManager.add({
        type: "warning",
        title: "Brand colour not saved",
        description: "The colour applies now but resets when Keel restarts.",
      });
    }
  }, []);

  const value = useMemo(
    () => ({ theme, resolvedTheme, setTheme, brand, setBrand }),
    [theme, resolvedTheme, setTheme, brand, setBrand],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const context = useContext(ThemeContext);
  if (!context) {
    throw new Error("useTheme must be used within a ThemeProvider.");
  }
  return context;
}
