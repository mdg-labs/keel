import { describe, expect, it } from "vitest";
import { transitionAllowed } from "@/features/items/editors/status";
import type { Status_Serialize } from "@/lib/bindings.gen";
import { cellKey, fullMatrix, matrixToPairs, pairsToMatrix, sameMatrix, withCell } from "./matrix";

function status(id: string, deleted = false): Status_Serialize {
  return {
    id,
    name: id,
    category: "todo",
    color: "#6b7280",
    rank: id,
    tombstone: deleted ? { deleted_at: 0, deleted_by: "u" } : null,
  };
}

const statuses = [status("a"), status("b"), status("c")];

describe("the transitions matrix", () => {
  it("round-trips an empty allow-list", () => {
    const matrix = pairsToMatrix([], statuses);
    expect(matrix.size).toBe(0);
    expect(matrixToPairs(matrix, statuses)).toEqual([]);
  });

  it("round-trips every move between different statuses", () => {
    const matrix = fullMatrix(statuses);
    const pairs = matrixToPairs(matrix, statuses);
    expect(pairs).toEqual([
      ["a", "b"],
      ["a", "c"],
      ["b", "a"],
      ["b", "c"],
      ["c", "a"],
      ["c", "b"],
    ]);
    expect(sameMatrix(pairsToMatrix(pairs, statuses), matrix)).toBe(true);
  });

  it("round-trips a single pair, and a pair is one way only", () => {
    const matrix = pairsToMatrix([["b", "c"]], statuses);
    expect(matrix.has(cellKey("b", "c"))).toBe(true);
    expect(matrix.has(cellKey("c", "b"))).toBe(false);
    expect(matrixToPairs(matrix, statuses)).toEqual([["b", "c"]]);
  });

  it("leaves out the pairs that allow nothing: a status to itself and a deleted end", () => {
    const withDeleted = [...statuses, status("d", true)];
    const matrix = pairsToMatrix(
      [
        ["a", "a"],
        ["a", "d"],
        ["d", "a"],
        ["a", "b"],
      ],
      withDeleted.filter((candidate) => !candidate.tombstone),
    );
    expect(matrixToPairs(matrix, statuses)).toEqual([["a", "b"]]);
  });

  it("orders the pairs by the order of the statuses, not of the cells checked", () => {
    let matrix = pairsToMatrix([], statuses);
    matrix = withCell(matrix, "c", "a", true);
    matrix = withCell(matrix, "a", "b", true);
    expect(matrixToPairs(matrix, statuses)).toEqual([
      ["a", "b"],
      ["c", "a"],
    ]);
    expect(matrixToPairs(withCell(matrix, "c", "a", false), statuses)).toEqual([["a", "b"]]);
  });

  it("saves the rule the status editors apply: a checked cell allows the move, an unchecked one refuses it", () => {
    const matrix = withCell(pairsToMatrix([], statuses), "a", "c", true);
    const pairs = matrixToPairs(matrix, statuses);
    expect(transitionAllowed(pairs, "a", "c")).toBe(true);
    expect(transitionAllowed(pairs, "c", "a")).toBe(false);
    expect(transitionAllowed(pairs, "a", "b")).toBe(false);
    expect(transitionAllowed(pairs, "b", "b")).toBe(true);
    // The full matrix and no allow-list agree on every move between different statuses.
    const full = matrixToPairs(fullMatrix(statuses), statuses);
    for (const from of statuses) {
      for (const to of statuses) {
        expect(transitionAllowed(full, from.id, to.id)).toBe(transitionAllowed(null, from.id, to.id));
      }
    }
  });
});
