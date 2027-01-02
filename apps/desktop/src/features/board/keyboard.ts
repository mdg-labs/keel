import { type KeyboardEvent as ReactKeyboardEvent, useRef } from "react";
import { KEYMAP, SEQUENCE_TIMEOUT_MS, stepsOf } from "@/features/commands/keymap";
import { stepOf } from "@/features/commands/shortcuts";
import { useReadOnly } from "@/lib/read-only";
import type { ItemRow_Serialize, StatusId, Status_Serialize } from "@/lib/bindings.gen";
import { useBoardDnd } from "./dnd/board-dnd";
import { arrayMove, type Following, type Move, neighbours } from "./dnd/drop";
import type { MoveOutcome } from "./dnd/use-move-card";

/** What a key of the keymap's `board` scope asks of the card that has the focus. */
export type BoardCommand =
  | "next-card"
  | "previous-card"
  | "previous-column"
  | "next-column"
  | "open"
  | "move-up"
  | "move-down"
  | "move-left"
  | "move-right";

const PREFIX = "board:";

/** How many frames the focus is waited for after a move: a second or so. */
const RESTORE_FRAMES = 60;

const COMMANDS: ReadonlyMap<string, BoardCommand> = new Map(
  KEYMAP.filter((binding) => binding.scope === "board").flatMap((binding) =>
    binding.keys.map((keys): [string, BoardCommand] => [
      keys,
      binding.id.slice(PREFIX.length) as BoardCommand,
    ]),
  ),
);

/**
 * The pairs of steps of the global sequences (`g` then `l`). A key of the board that ends one of
 * them, pressed right after its first step, belongs to the shortcut layer.
 */
const GLOBAL_PAIRS: ReadonlySet<string> = new Set(
  KEYMAP.filter((binding) => binding.scope === "global").flatMap((binding) =>
    binding.keys.flatMap((keys) => {
      const [first, second] = stepsOf(keys);
      return second === undefined ? [] : [`${first} ${second}`];
    }),
  ),
);

/** A card on the board: a sortable item of a column (`SortableCard`). */
const CARD = "[data-slot=board-card][data-item-id]";
/** The element of a card that takes the keyboard focus for the card: its title button (`ItemCard`). */
const CARD_FOCUS = "[data-slot=item-card] > button";
/** A lane of the board (`Column`). */
const LANE = "section[data-status]";

/**
 * The title button of the card that a key press is for, or `null` when the press is not for a card:
 * it must come from the title button itself, inside the element the handler is on (a press in a
 * popup or a dialog that React lifts through its portal is not), and nothing may have handled it.
 * Everywhere else on a card a key belongs to the control that has the focus.
 */
function titleOf(event: ReactKeyboardEvent<HTMLElement>): HTMLElement | null {
  const target = event.target;
  if (!(target instanceof HTMLElement) || !event.currentTarget.contains(target)) return null;
  if (event.defaultPrevented || event.nativeEvent.isComposing) return null;
  return target.matches(CARD_FOCUS) && target.closest(CARD) ? target : null;
}

/**
 * Where the focus goes from the card at `row` of the lane at `column`, for a movement, when the
 * lanes hold `counts` cards: the next or previous card of the lane, or the card at the same
 * place (or the last one) of the next lane that has cards, so an empty lane is passed through.
 * `null` where there is nowhere to go, and for a command that is not a movement.
 */
export function destination(
  command: BoardCommand,
  column: number,
  row: number,
  counts: readonly number[],
): [number, number] | null {
  if (command === "next-card") return row + 1 < (counts[column] ?? 0) ? [column, row + 1] : null;
  if (command === "previous-card") return row > 0 ? [column, row - 1] : null;
  let step: number;
  if (command === "next-column") step = 1;
  else if (command === "previous-column") step = -1;
  else return null;
  for (let at = column + step; at >= 0 && at < counts.length; at += step) {
    const count = counts[at] ?? 0;
    if (count > 0) return [at, Math.min(row, count - 1)];
  }
  return null;
}

/** The title buttons of the cards of a lane, top to bottom. */
function titlesOf(lane: Element): HTMLElement[] {
  return [...lane.querySelectorAll<HTMLElement>(`${CARD} ${CARD_FOCUS}`)];
}

/**
 * Puts the focus back on the card of item `id` once it is drawn again, if it has been lost: a card
 * that moves to another column, or comes back after a refusal, is a new element.
 */
function restoreFocus(id: string) {
  let frames = 0;
  const attempt = () => {
    const active = document.activeElement;
    if (active && active !== document.body) return;
    const title = document.querySelector<HTMLElement>(
      `${CARD}[data-item-id="${CSS.escape(id)}"] ${CARD_FOCUS}`,
    );
    if (title) title.focus();
    else if ((frames += 1) < RESTORE_FRAMES) requestAnimationFrame(attempt);
  };
  requestAnimationFrame(attempt);
}

/** The column a card is moved to from `from` in a direction, and whether the workflow allows it. */
export type Shift = { to: Status_Serialize | null; allowed: boolean };

/** What the keys of a card need of the board around its column. */
export type BoardKeys = {
  /** The column next to `from` in the direction (`null` at the edge), and whether a card may move there. */
  shift: (from: StatusId, direction: -1 | 1) => Shift;
  /** The card at the end of a column as the core has it now, `null` for a column without cards. */
  lastOf: (status: StatusId) => Promise<string | null>;
  /** Tells assistive technology what happened. */
  announce: (text: string) => void;
};

/**
 * The keyboard of a lane's cards, for the element that holds them (`onKeyDown`). The title of
 * every card is its focus target. The arrows and `h`, `j`, `k`, `l` move between the cards and
 * the lanes, Enter opens the item (it is the title button's own click), and Alt with an arrow
 * moves the card: up and down in its lane (`ReorderItem`), left and right to the next lane,
 * placed last there (`SetStatus` and `ReorderItem` in one command, as a drop sends them). Every
 * move is announced, a forbidden one does nothing and says why, and the focus is on the card
 * again once it is drawn in its place.
 */
export function useCardKeys({
  status,
  ids,
  rows,
  following,
  keys,
}: {
  status: Status_Serialize;
  /** The cards of the lane as it shows them, and the same cards as rows. */
  ids: readonly string[];
  rows: readonly ItemRow_Serialize[];
  following: Following;
  keys: BoardKeys;
}) {
  const { moveCard } = useBoardDnd();
  const readOnly = useReadOnly();
  const previous = useRef({ step: "", at: 0 });

  async function send(
    name: string,
    id: string,
    move: Move,
    between: Parameters<typeof moveCard>[1],
    done: string,
  ) {
    restoreFocus(id);
    let outcome: MoveOutcome;
    try {
      outcome = await moveCard(move, between);
    } catch (failure) {
      outcome = { type: "refused", message: failure instanceof Error ? failure.message : String(failure) };
    }
    if (outcome.type === "busy") return;
    if (outcome.type === "moved") keys.announce(done);
    else if (outcome.type === "unknown") {
      keys.announce(`It is not known whether ${name} was moved. ${outcome.message}`);
    } else {
      keys.announce(`${name} was not moved. ${outcome.message ?? "The workspace is read-only."}`);
    }
    restoreFocus(id);
  }

  function move(command: BoardCommand, id: string) {
    const index = ids.indexOf(id);
    const row = rows[index];
    if (!row) return;
    const name = row.node.title;
    if (readOnly) {
      keys.announce(`${name} stays where it is: the workspace is read-only.`);
      return;
    }
    if (command === "move-up" || command === "move-down") {
      const up = command === "move-up";
      const to = index + (up ? -1 : 1);
      if (to < 0 || to >= ids.length) {
        const end = up ? "first" : following === null ? "last" : "last of the loaded cards";
        keys.announce(`${name} is already the ${end} in ${status.name}.`);
        return;
      }
      const order = arrayMove(ids, index, to);
      void send(
        name,
        id,
        { id, row, from: status.id, to: status.id, before: order[to + 1] ?? null },
        neighbours(order, to, following),
        `${name} moved ${up ? "up" : "down"} to position ${to + 1} in ${status.name}.`,
      );
      return;
    }
    const shift = keys.shift(status.id, command === "move-left" ? -1 : 1);
    if (shift.to === null) {
      const edge = command === "move-left" ? "first" : "last";
      keys.announce(`${name} is already in the ${edge} column.`);
      return;
    }
    const target = shift.to;
    if (!shift.allowed) {
      keys.announce(
        `${name} cannot move to ${target.name}: the workflow does not allow it. It stays in ${status.name}.`,
      );
      return;
    }
    void send(
      name,
      id,
      { id, row, from: status.id, to: target.id, before: null },
      async () => [await keys.lastOf(target.id), null],
      `${name} moved to ${target.name}, as the last card.`,
    );
  }

  return (event: ReactKeyboardEvent<HTMLElement>) => {
    const title = titleOf(event);
    if (!title) return;
    const step = stepOf(event.nativeEvent);
    const before = previous.current;
    previous.current = { step, at: event.timeStamp };
    const command = COMMANDS.get(step);
    // Enter is the title button's own click, which opens the panel.
    if (!command || command === "open") return;
    // `g` then `l` goes to the list: the second key is the layer's, not a move to the next lane.
    if (
      event.timeStamp - before.at < SEQUENCE_TIMEOUT_MS &&
      GLOBAL_PAIRS.has(`${before.step} ${step}`)
    ) {
      return;
    }
    const card = title.closest(CARD) as HTMLElement;
    const lane = title.closest(LANE);
    if (!lane) return;
    // The key is taken even where it does nothing, or Alt and an arrow would go back in the history.
    event.preventDefault();
    if (command.startsWith("move-")) {
      if (!event.repeat) move(command, card.dataset.itemId as string);
      return;
    }
    const lanes = [...(lane.parentElement?.querySelectorAll<HTMLElement>(`:scope > ${LANE}`) ?? [])];
    const titles = lanes.map(titlesOf);
    const column = lanes.indexOf(lane as HTMLElement);
    const row = titles[column]?.indexOf(title) ?? -1;
    if (column < 0 || row < 0) return;
    const target = destination(
      command,
      column,
      row,
      titles.map((cards) => cards.length),
    );
    const to = target ? titles[target[0]]?.[target[1]] : undefined;
    if (!to || to === title) return;
    to.focus();
    to.scrollIntoView({ block: "nearest", inline: "nearest" });
  };
}
