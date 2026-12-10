import { MonitorIcon, MoonIcon, SunIcon, type LucideIcon } from "lucide-react";
import { useTheme } from "@/components/theme-provider";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { isTheme, type Theme } from "@/lib/theme";

const OPTIONS: { value: Theme; label: string; icon: LucideIcon }[] = [
  { value: "light", label: "Light theme", icon: SunIcon },
  { value: "dark", label: "Dark theme", icon: MoonIcon },
  { value: "system", label: "System theme", icon: MonitorIcon },
];

export function ThemeSwitch() {
  const { theme, setTheme } = useTheme();

  return (
    <ToggleGroup
      aria-label="Theme"
      onValueChange={(value: string[]) => {
        const next = value[0];
        // Pressing the active option again yields an empty value; the theme stays.
        if (isTheme(next)) setTheme(next);
      }}
      size="sm"
      value={[theme]}
      variant="outline"
    >
      {OPTIONS.map(({ value, label, icon: Icon }) => (
        <ToggleGroupItem aria-label={label} key={value} value={value}>
          <Icon aria-hidden="true" />
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}
