import type { StatusId, Status_Serialize } from "@/lib/bindings.gen";

/**
 * The moves of a workflow's allow-list as the cells of a from x to matrix: the keys (`cellKey`) of
 * the checked cells. Staying in a status is always allowed (`transitionAllowed`), so the diagonal
 * has no cell, and a pair that names a deleted status allows nothing, so it has none either.
 */
export type Matrix = ReadonlySet<string>;

export function cellKey(from: StatusId, to: StatusId): string {
  return JSON.stringify([from, to]);
}

/** The matrix of an allow-list over the live `statuses`. */
export function pairsToMatrix(
  pairs: readonly (readonly [StatusId, StatusId])[],
  statuses: readonly Status_Serialize[],
): Matrix {
  const live = new Set(statuses.map((status) => status.id));
  const cells = new Set<string>();
  for (const [from, to] of pairs) {
    if (from !== to && live.has(from) && live.has(to)) cells.add(cellKey(from, to));
  }
  return cells;
}

/** The allow-list of a matrix: its checked cells as `(from, to)` pairs, in the order of `statuses`. */
export function matrixToPairs(
  matrix: Matrix,
  statuses: readonly Status_Serialize[],
): [StatusId, StatusId][] {
  const pairs: [StatusId, StatusId][] = [];
  for (const from of statuses) {
    for (const to of statuses) {
      if (from.id !== to.id && matrix.has(cellKey(from.id, to.id))) pairs.push([from.id, to.id]);
    }
  }
  return pairs;
}

/** The matrix with every move between different statuses checked: the same rule as no allow-list. */
export function fullMatrix(statuses: readonly Status_Serialize[]): Matrix {
  const cells = new Set<string>();
  for (const from of statuses) {
    for (const to of statuses) {
      if (from.id !== to.id) cells.add(cellKey(from.id, to.id));
    }
  }
  return cells;
}

/** Whether two matrices check the same cells. */
export function sameMatrix(a: Matrix, b: Matrix): boolean {
  return a.size === b.size && [...a].every((key) => b.has(key));
}

/** `matrix` with the cell from `from` to `to` checked or not. */
export function withCell(matrix: Matrix, from: StatusId, to: StatusId, checked: boolean): Matrix {
  const cells = new Set(matrix);
  if (checked) cells.add(cellKey(from, to));
  else cells.delete(cellKey(from, to));
  return cells;
}
