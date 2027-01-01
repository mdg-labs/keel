import { useEffect, useRef } from "react";
import { CLOSED_SELECT } from "@/components/ui/select";
import { KEYMAP, stepsOf } from "./keymap";
import type { ActionContext } from "./registry";
import { useRegisteredActions } from "./registry-context";

/** How long the first key of a sequence waits for the next. */
const SEQUENCE_TIMEOUT_MS = 1500;

const MODIFIER_KEYS = new Set(["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock"]);

type KeyPress = Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "metaKey" | "shiftKey">;

/**
 * The step of the keymap a key press is: the `key` with the modifiers before it (`ctrl+k`), where
 * a letter is lower case unless Shift is held, and Shift is named only for a key that has a name of
 * its own (`shift+ArrowDown`), since it is in the character of the others (`?`).
 */
export function stepOf(event: KeyPress): string {
  const named = event.key.length > 1;
  const key = !named && !event.shiftKey ? event.key.toLowerCase() : event.key;
  const modifiers = [
    event.ctrlKey ? "ctrl" : "",
    event.altKey ? "alt" : "",
    event.metaKey ? "meta" : "",
    named && event.shiftKey ? "shift" : "",
  ].filter(Boolean);
  return [...modifiers, key].join("+");
}

const TEXT_CONTROLS = [
  "input",
  "textarea",
  "select",
  "[contenteditable]:not([contenteditable=false])",
  "[role=textbox]",
  "[role=combobox]",
  "[role=searchbox]",
  "[role=spinbutton]",
].join(",");

/** Whether the target of a key press is where text is typed, so that a key in it is a character. */
export function takesText(target: EventTarget | null): boolean {
  const control = target instanceof Element ? target.closest(TEXT_CONTROLS) : null;
  // A select's trigger has the role of a combobox also where nothing can be typed into it.
  return control !== null && !control.matches(CLOSED_SELECT);
}

const OVERLAYS = "[role=dialog],[role=alertdialog],[role=menu],[role=listbox]";

/** Popups that take the whole window while they are open; the item panel is not one of them. */
const MODAL_DIALOGS = [
  "[data-slot=dialog-popup]",
  "[data-slot=alert-dialog-popup]",
  "[data-slot=command-dialog-popup]",
]
  .map((selector) => `${selector}:not([data-ending-style])`)
  .join(",");

/**
 * Whether the target of a key press is in a dialog, a menu or a list of options, which handle
 * their keys themselves, or a modal dialog is open.
 */
export function inOverlay(target: EventTarget | null): boolean {
  if (target instanceof Element && target.closest(OVERLAYS)) return true;
  return document.querySelector(MODAL_DIALOGS) !== null;
}

/** A global binding, with the action it runs and the steps of each way to press it. */
const GLOBAL_WAYS = KEYMAP.filter((binding) => binding.scope === "global").flatMap((binding) =>
  binding.keys.map((keys) => ({ id: binding.id, steps: stepsOf(keys) })),
);

const startsWith = (steps: readonly string[], typed: readonly string[]) =>
  typed.every((step, index) => steps[index] === step);

/**
 * The shortcut layer: runs the registered action of a global binding of the keymap when its keys
 * are pressed, a sequence (`g` then `l`) in order and within a moment of each other. Nothing runs
 * while `enabled` is false, for a key held down or combined with Ctrl, Alt or Meta, or for a key
 * that something else has handled (it is `defaultPrevented`), and a key typed into a field or an
 * editor, or in a dialog or a menu, is left to it. An action that is not registered or not
 * available where the user is does not run, and its key is not taken.
 */
export function useShortcuts(context: ActionContext, enabled: boolean): void {
  const registered = useRegisteredActions();
  const typed = useRef<string[]>([]);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    const forget = () => {
      window.clearTimeout(timer.current);
      typed.current = [];
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (MODIFIER_KEYS.has(event.key)) return;
      const step = stepOf(event);
      if (
        !enabled ||
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        event.ctrlKey ||
        event.altKey ||
        event.metaKey ||
        takesText(event.target) ||
        inOverlay(event.target)
      ) {
        forget();
        return;
      }
      const ways = GLOBAL_WAYS.flatMap(({ id, steps }) => {
        const action = registered.find((candidate) => candidate.id === id);
        return action && (action.isAvailable?.(context) ?? true) ? [{ action, steps }] : [];
      });
      // A key that does not continue the sequence begins one of its own.
      const attempts = typed.current.length > 0 ? [[...typed.current, step], [step]] : [[step]];
      forget();
      for (const attempt of attempts) {
        const done = ways.find(
          ({ steps }) => steps.length === attempt.length && startsWith(steps, attempt),
        );
        if (done) {
          event.preventDefault();
          done.action.run(context);
          return;
        }
        if (ways.some(({ steps }) => steps.length > attempt.length && startsWith(steps, attempt))) {
          event.preventDefault();
          typed.current = attempt;
          timer.current = window.setTimeout(forget, SEQUENCE_TIMEOUT_MS);
          return;
        }
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [registered, context, enabled]);

  useEffect(() => () => window.clearTimeout(timer.current), []);
}
