import { describe, expect, it, vi } from "vitest";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { node } from "@/test/mock-core";
import {
  applyMove,
  arrayMove,
  type Between,
  countChange,
  dropCommand,
  type Move,
  neighbours,
} from "./drop";

function row(id: string): ItemRow_Serialize {
  return { node: node(id, "task", `KEEL-${id}`, id), shown_status: null, shown_parent: "p1", project: "p1" };
}

const rows = (...ids: string[]) => ids.map(row);
const ids = (shown: readonly ItemRow_Serialize[]) => shown.map((r) => r.node.id);

const move = (over: Partial<Move> = {}): Move => ({
  id: "x",
  row: row("x"),
  from: "a",
  to: "b",
  before: null,
  ...over,
});

describe("applyMove", () => {
  it("takes the card out of the column it came from", () => {
    expect(ids(applyMove(rows("1", "x", "2"), "a", move()))).toEqual(["1", "2"]);
  });

  it("puts the card right before the one it is dropped before, or at the end", () => {
    expect(ids(applyMove(rows("1", "2"), "b", move({ before: "2" })))).toEqual(["1", "x", "2"]);
    expect(ids(applyMove(rows("1", "2"), "b", move({ before: null })))).toEqual(["1", "2", "x"]);
  });

  it("puts the card at the end when the card it is before is not there any more", () => {
    expect(ids(applyMove(rows("1", "2"), "b", move({ before: "gone" })))).toEqual(["1", "2", "x"]);
  });

  it("moves a card inside its column, and lists it once when the column already has it", () => {
    const inside = move({ from: "a", to: "a", before: "1" });
    expect(ids(applyMove(rows("1", "2", "x"), "a", inside))).toEqual(["x", "1", "2"]);
    expect(ids(applyMove(rows("1", "x", "2"), "b", move({ before: "2" })))).toEqual(["1", "x", "2"]);
  });

  it("leaves the other columns and a board without a move alone", () => {
    const shown = rows("1", "2");
    expect(applyMove(shown, "c", move())).toBe(shown);
    expect(applyMove(shown, "a", null)).toBe(shown);
  });
});

describe("countChange", () => {
  it("counts the card in the column it goes to and out of the one it came from", () => {
    expect(countChange(rows("1", "x"), "a", move())).toBe(-1);
    expect(countChange(rows("1"), "b", move())).toBe(1);
    expect(countChange(rows("1"), "c", move())).toBe(0);
  });

  it("changes nothing once the columns say the same, or for a move inside a column", () => {
    expect(countChange(rows("1"), "a", move())).toBe(0);
    expect(countChange(rows("1", "x"), "b", move())).toBe(0);
    expect(countChange(rows("1", "x"), "a", move({ to: "a" }))).toBe(0);
  });
});

describe("neighbours", () => {
  const shown = ["1", "2", "3"];

  it("names the card above and the card below, and nothing at an end", () => {
    expect(neighbours(shown, 0, null)).toEqual([null, "2"]);
    expect(neighbours(shown, 1, null)).toEqual(["1", "3"]);
    expect(neighbours(shown, 2, null)).toEqual(["2", null]);
    expect(neighbours(["x"], 0, null)).toEqual([null, null]);
  });

  it("names the first card that is not loaded below the last loaded one, and only there", async () => {
    const read = vi.fn(() => Promise.resolve("4"));
    expect(neighbours(shown, 1, read)).toEqual(["1", "3"]);
    expect(read).not.toHaveBeenCalled();
    const last = neighbours(shown, 2, read);
    expect(typeof last).toBe("function");
    expect(await (last as () => Promise<Between>)()).toEqual(["2", "4"]);
    expect(read).toHaveBeenCalledTimes(1);
    expect(await (neighbours(["x"], 0, read) as () => Promise<Between>)()).toEqual([null, "4"]);
  });

  it("names nothing below the first card that is not loaded when there is none", async () => {
    const read = vi.fn(() => Promise.resolve(null));
    expect(await (neighbours(shown, 2, read) as () => Promise<Between>)()).toEqual(["2", null]);
  });

  it("follows an array move", () => {
    expect(arrayMove(["1", "2", "3", "4"], 3, 0)).toEqual(["4", "1", "2", "3"]);
    expect(arrayMove(["1", "2", "3", "4"], 0, 2)).toEqual(["2", "3", "1", "4"]);
  });
});

describe("dropCommand", () => {
  it("is a reorder for a drop in the column the card is in", () => {
    expect(dropCommand(move({ to: "a" }), ["1", "2"])).toEqual({
      type: "reorder_item",
      id: "x",
      between: ["1", "2"],
    });
  });

  it("is one batch of the status change and the reorder for another column", () => {
    expect(dropCommand(move(), [null, "2"])).toEqual({
      type: "batch",
      commands: [
        { type: "set_status", id: "x", status: "b" },
        { type: "reorder_item", id: "x", between: [null, "2"] },
      ],
    });
  });
});
