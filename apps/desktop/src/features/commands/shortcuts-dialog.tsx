import { Fragment, useRef } from "react";
import { ShortcutHint } from "@/components/marks";
import {
  Dialog,
  DialogDescription,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "@/components/ui/dialog";
import { type Binding, bindingOf, KEYMAP, stepLabel, stepsOf } from "./keymap";
import { useRegisteredActions } from "./registry-context";

type Entry = { id: string; title: string; ways: readonly (readonly (readonly string[])[])[] };
type Section = { group: string; entries: Entry[] };

/** The ways to press a binding, each as its steps' hints. */
const waysOf = (keys: readonly string[]) =>
  keys.map((way) => stepsOf(way).map(stepLabel));

function entryOf(binding: Binding): Entry {
  return { id: binding.id, title: binding.title, ways: waysOf(binding.keys) };
}

/**
 * The shortcuts under their headings: those of the registered actions first, in the order the
 * actions are registered, then the keys of the list and the ones something else handles (`scope`
 * `list` and `elsewhere` in the keymap), which are not actions.
 */
function sectionsOf(
  actions: readonly { id: string; title: string; group: string; shortcut?: readonly string[] }[],
): Section[] {
  const sections: Section[] = [];
  const add = (group: string, entry: Entry) => {
    const section = sections.find((candidate) => candidate.group === group);
    if (section) section.entries.push(entry);
    else sections.push({ group, entries: [entry] });
  };
  for (const action of actions) {
    if (!action.shortcut) continue;
    const binding = bindingOf(action.id);
    add(action.group, {
      id: action.id,
      title: action.title,
      ways: binding ? waysOf(binding.keys) : [[action.shortcut]],
    });
  }
  for (const binding of KEYMAP) {
    if (binding.scope !== "global") add(binding.group, entryOf(binding));
  }
  return sections;
}

function Ways({ ways }: { ways: Entry["ways"] }) {
  return (
    <span className="flex flex-wrap items-center justify-end gap-x-2 gap-y-1 text-muted-foreground text-xs">
      {ways.map((steps, way) => (
        <Fragment key={steps.map((step) => step.join("+")).join(" ")}>
          {way > 0 ? <span>or</span> : null}
          {steps.map((step, index) => (
            <Fragment key={step.join("+")}>
              {index > 0 ? <span>then</span> : null}
              <span className="flex items-center gap-1">
                {step.map((key) => (
                  <ShortcutHint key={key}>{key}</ShortcutHint>
                ))}
              </span>
            </Fragment>
          ))}
        </Fragment>
      ))}
    </span>
  );
}

/**
 * The dialog that lists every shortcut (docs/design.md section 6.7): the registered actions that
 * have one, and the keys of the list and of the places that handle their own. Opened by `?`, and by
 * the "Keyboard shortcuts" action of the palette.
 */
export function ShortcutsDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const sections = sectionsOf(useRegisteredActions());
  // The focus starts on the dialog, not on its close button: a tooltip opens there and would take
  // the first Esc.
  const popup = useRef<HTMLDivElement>(null);
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogPopup className="max-w-xl" initialFocus={popup} ref={popup}>
        <DialogHeader>
          <DialogTitle>Keyboard shortcuts</DialogTitle>
          <DialogDescription>
            Keys are ignored while you type in a field. A sequence is pressed one key after the other.
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <div className="flex flex-col gap-5">
            {sections.map((section) => (
              <section aria-label={section.group} key={section.group}>
                <h3 className="pb-1 font-medium text-muted-foreground text-xs">{section.group}</h3>
                <ul>
                  {section.entries.map((entry) => (
                    <li
                      className="flex min-h-8 items-center justify-between gap-4 border-b text-ui last:border-b-0"
                      key={entry.id}
                    >
                      <span>{entry.title}</span>
                      <Ways ways={entry.ways} />
                    </li>
                  ))}
                </ul>
              </section>
            ))}
          </div>
        </DialogPanel>
      </DialogPopup>
    </Dialog>
  );
}
