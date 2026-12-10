import {
  CalendarDaysIcon,
  EllipsisIcon,
  FolderIcon,
  InboxIcon,
  KanbanIcon,
  ListTodoIcon,
  PlusIcon,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";
import { AppVersion } from "@/components/app-version";
import { useTheme } from "@/components/theme-provider";
import { ThemeSwitch } from "@/components/theme-switch";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardDescription,
  CardHeader,
  CardPanel,
  CardTitle,
} from "@/components/ui/card";
import {
  Command,
  CommandCollection,
  CommandDialog,
  CommandDialogPopup,
  CommandDialogTrigger,
  CommandEmpty,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandList,
  CommandPanel,
} from "@/components/ui/command";
import {
  Dialog,
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Kbd, KbdGroup } from "@/components/ui/kbd";
import {
  Menu,
  MenuItem,
  MenuPopup,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
  SidebarTrigger,
} from "@/components/ui/sidebar";
import { toastManager } from "@/components/ui/toast";
import type { Theme } from "@/lib/theme";

const NAVIGATION: { label: string; icon: LucideIcon; active?: boolean }[] = [
  { label: "Inbox", icon: InboxIcon, active: true },
  { label: "My tasks", icon: ListTodoIcon },
  { label: "Board", icon: KanbanIcon },
  { label: "Calendar", icon: CalendarDaysIcon },
];

const PROJECTS = ["Website relaunch", "Q1 planning", "Hiring"];

type PaletteItem = { value: string; label: string; theme: Theme };
type PaletteGroup = { value: string; items: PaletteItem[] };

const PALETTE: PaletteGroup[] = [
  {
    value: "Theme",
    items: [
      { value: "theme-light", label: "Use light theme", theme: "light" },
      { value: "theme-dark", label: "Use dark theme", theme: "dark" },
      { value: "theme-system", label: "Follow system theme", theme: "system" },
    ],
  },
];

function CommandPalette() {
  const [open, setOpen] = useState(false);
  const { setTheme } = useTheme();

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "k" && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        setOpen((current) => !current);
      }
    }
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <CommandDialog onOpenChange={setOpen} open={open}>
      <CommandDialogTrigger render={<Button variant="outline" />}>
        Command palette
        <KbdGroup>
          <Kbd>Ctrl</Kbd>
          <Kbd>K</Kbd>
        </KbdGroup>
      </CommandDialogTrigger>
      <CommandDialogPopup aria-label="Command palette">
        <Command items={PALETTE}>
          <CommandInput placeholder="Type a command…" />
          <CommandPanel>
            <CommandEmpty>No commands found.</CommandEmpty>
            <CommandList>
              {(group: PaletteGroup) => (
                <CommandGroup items={group.items} key={group.value}>
                  <CommandGroupLabel>{group.value}</CommandGroupLabel>
                  <CommandCollection>
                    {(item: PaletteItem) => (
                      <CommandItem
                        key={item.value}
                        onClick={() => {
                          setTheme(item.theme);
                          setOpen(false);
                        }}
                        value={item.value}
                      >
                        {item.label}
                      </CommandItem>
                    )}
                  </CommandCollection>
                </CommandGroup>
              )}
            </CommandList>
          </CommandPanel>
        </Command>
      </CommandDialogPopup>
    </CommandDialog>
  );
}

function NewTaskDialog() {
  return (
    <Dialog>
      <DialogTrigger render={<Button />}>
        <PlusIcon aria-hidden="true" />
        New task
      </DialogTrigger>
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>New task</DialogTitle>
          <DialogDescription>
            Sample dialog; nothing is saved.
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <Field>
            <FieldLabel>Title</FieldLabel>
            <Input placeholder="Write the release notes" />
          </Field>
        </DialogPanel>
        <DialogFooter>
          <DialogClose render={<Button variant="ghost" />}>Cancel</DialogClose>
          <DialogClose
            onClick={() =>
              toastManager.add({
                type: "success",
                title: "Task created",
                description: "Sample toast; nothing was saved.",
              })
            }
            render={<Button type="button" />}
          >
            Create
          </DialogClose>
        </DialogFooter>
      </DialogPopup>
    </Dialog>
  );
}

function ActionsMenu() {
  return (
    <Menu>
      <MenuTrigger
        render={<Button aria-label="More actions" size="icon" variant="outline" />}
      >
        <EllipsisIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuPopup align="end">
        <MenuItem>Rename</MenuItem>
        <MenuItem>Duplicate</MenuItem>
        <MenuSeparator />
        <MenuItem variant="destructive">Delete</MenuItem>
      </MenuPopup>
    </Menu>
  );
}

/** Sample screen that exercises the coss primitives in both themes (M0 spike, not a real view). */
export function SampleScreen() {
  return (
    <SidebarProvider>
      <Sidebar>
        <SidebarHeader>
          <span className="px-2 font-heading font-semibold text-sidebar-primary">
            Keel
          </span>
        </SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupLabel>Workspace</SidebarGroupLabel>
            <SidebarGroupContent>
              <SidebarMenu>
                {NAVIGATION.map(({ label, icon: Icon, active }) => (
                  <SidebarMenuItem key={label}>
                    <SidebarMenuButton isActive={active}>
                      <Icon aria-hidden="true" />
                      <span>{label}</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          <SidebarGroup>
            <SidebarGroupLabel>Projects</SidebarGroupLabel>
            <SidebarGroupContent>
              <SidebarMenu>
                {PROJECTS.map((project) => (
                  <SidebarMenuItem key={project}>
                    <SidebarMenuButton>
                      <FolderIcon aria-hidden="true" />
                      <span>{project}</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                ))}
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
        </SidebarContent>
        <SidebarFooter>
          <ThemeSwitch />
          <AppVersion />
        </SidebarFooter>
      </Sidebar>
      <SidebarInset>
        <header className="flex h-14 items-center gap-2 border-b px-4">
          <SidebarTrigger />
          <h1 className="font-heading font-semibold text-lg">Inbox</h1>
          <div className="ms-auto flex items-center gap-2">
            <CommandPalette />
            <Button
              onClick={() =>
                toastManager.add({
                  type: "info",
                  title: "Sample toast",
                  description: "Toasts follow the active theme.",
                })
              }
              variant="outline"
            >
              Show toast
            </Button>
            <ActionsMenu />
            <NewTaskDialog />
          </div>
        </header>
        <main className="grid gap-4 p-6 md:grid-cols-2">
          <Card>
            <CardHeader>
              <CardTitle>Design tokens</CardTitle>
              <CardDescription>
                Surfaces, text and borders come from the light and dark token sets.
              </CardDescription>
            </CardHeader>
            <CardPanel className="flex flex-wrap gap-2">
              <Badge>Default</Badge>
              <Badge variant="info">Info</Badge>
              <Badge variant="success">Success</Badge>
              <Badge variant="warning">Warning</Badge>
              <Badge variant="error">Error</Badge>
            </CardPanel>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>Typography</CardTitle>
              <CardDescription>Inter for text, Geist Mono for code.</CardDescription>
            </CardHeader>
            <CardPanel>
              <code className="rounded-md bg-muted px-1.5 py-0.5 text-sm">
                keel task list --status open
              </code>
            </CardPanel>
          </Card>
        </main>
      </SidebarInset>
    </SidebarProvider>
  );
}
