import type {
  Command_Deserialize,
  Filter_Deserialize,
  ItemRow_Serialize,
  Query_Deserialize,
  SortSpec_Deserialize,
  StatusId,
} from "@/lib/bindings.gen";
import { ask } from "@/lib/core";

/**
 * A card moved to a place in a column: where it came from, where it goes, and the card it is
 * shown right before in the target column (`null` for the end of the loaded cards). `row` is the
 * card as it was when it was picked up.
 */
export type Move = {
  id: string;
  row: ItemRow_Serialize;
  from: StatusId;
  to: StatusId;
  before: string | null;
};

/** The two cards a card is dropped between: the one above it and the one below it, `null` for an end. */
export type Between = [string | null, string | null];

/** The cards a column shows once `move` is applied: the moved card is out of its old place and in its new one. */
export function applyMove(
  rows: readonly ItemRow_Serialize[],
  status: StatusId,
  move: Move | null,
): readonly ItemRow_Serialize[] {
  if (move === null || (status !== move.from && status !== move.to)) return rows;
  const rest = rows.filter((row) => row.node.id !== move.id);
  if (status !== move.to) return rest;
  const at = move.before === null ? -1 : rest.findIndex((row) => row.node.id === move.before);
  if (at < 0) return [...rest, move.row];
  return [...rest.slice(0, at), move.row, ...rest.slice(at)];
}

/**
 * How much a column's count changes while `move` is shown: the card has left the column it came
 * from and is in the one it goes to, unless the column's loaded cards already say so (the
 * answer after the move has arrived).
 */
export function countChange(
  rows: readonly ItemRow_Serialize[],
  status: StatusId,
  move: Move | null,
): number {
  if (move === null || move.from === move.to) return 0;
  const listed = rows.some((row) => row.node.id === move.id);
  if (status === move.to) return listed ? 0 : 1;
  if (status === move.from) return listed ? -1 : 0;
  return 0;
}

/** `ids` with the entry at `from` moved to `to`. */
export function arrayMove<T>(ids: readonly T[], from: number, to: number): T[] {
  const moved = [...ids];
  const [taken] = moved.splice(from, 1);
  moved.splice(to, 0, taken);
  return moved;
}

/**
 * Reads the first card of a column that is not loaded; `null` for a column that has no more
 * cards. The card is read when it is needed, so that it is the one the column has now.
 */
export type Following = (() => Promise<string | null>) | null;

/**
 * A `Following` for the cards `filter` matches in the order of `sort`, `loaded` of which are
 * shown and the last of them is `last`. One read of two cards from the place of `last` answers
 * both what the card below it is and whether it is still the last loaded card there: another
 * change may have moved cards since they were loaded, and then the place after `loaded` cards is
 * not the place after `last`, so the read fails instead of naming a card that is not the next one.
 */
export function readFollowing(
  filter: Filter_Deserialize,
  sort: readonly SortSpec_Deserialize[],
  loaded: number,
  last: string,
): () => Promise<string | null> {
  return async () => {
    const question: Query_Deserialize = {
      type: "items",
      filter,
      sort: [...sort],
      page: { limit: 2, offset: loaded - 1 },
    };
    const { rows } = await ask(question, "items");
    if (rows[0]?.node.id !== last) {
      throw new Error("The items have changed since they were loaded. Try again.");
    }
    return rows[1]?.node.id ?? null;
  };
}

/**
 * The neighbours of the card at `index` in a column's cards as they are shown, itself included.
 * Ranks belong to the whole project, so naming the cards that are shown next to it puts the card
 * between them whatever else lies in between (cards another filter hides, items of other
 * columns). At the end of the loaded cards of a column that has more, the card below it is the
 * first one that is not loaded (`following`): a card put after the last loaded one alone could
 * end up behind the ones that follow it, since a rank put after a card takes no account of them.
 * That card has to be read, so the neighbours are then a function that reads it.
 */
export function neighbours(
  ids: readonly string[],
  index: number,
  following: Following,
): Between | (() => Promise<Between>) {
  const above = ids[index - 1] ?? null;
  const below = ids[index + 1];
  if (below !== undefined || following === null) return [above, below ?? null];
  return async () => [above, await following()];
}

/**
 * The one command a drop sends: a reorder inside a column, and for another column a batch of the
 * status change and the reorder, which the core commits as one change or not at all.
 */
export function dropCommand(move: Move, between: Between): Command_Deserialize {
  const reorder: Command_Deserialize = { type: "reorder_item", id: move.id, between };
  if (move.from === move.to) return reorder;
  return {
    type: "batch",
    commands: [{ type: "set_status", id: move.id, status: move.to }, reorder],
  };
}
