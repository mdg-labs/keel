/** The smallest single replacement that turns `from` into `to`: common prefix and common suffix. */
export function minimalChange(from: string, to: string): { start: number; fromEnd: number; toEnd: number } {
  const max = Math.min(from.length, to.length);
  let start = 0;
  while (start < max && from.charCodeAt(start) === to.charCodeAt(start)) start++;
  let suffix = 0;
  while (suffix < max - start && from.charCodeAt(from.length - 1 - suffix) === to.charCodeAt(to.length - 1 - suffix)) {
    suffix++;
  }
  return { start, fromEnd: from.length - suffix, toEnd: to.length - suffix };
}

/** Where an offset in `from` lands in `to`, mapped through their minimal change. */
export function mapOffset(from: string, to: string, offset: number): number {
  const { start, fromEnd, toEnd } = minimalChange(from, to);
  if (offset <= start) return offset;
  if (offset >= fromEnd) return offset + (toEnd - fromEnd);
  return toEnd;
}

/** Number of lines of `a` that are not part of a longest common line subsequence with `b`. */
export const changedLines = (a: string, b: string): number => lineDiff(a, b).removed.length;

/** The lines of `a` that are not in a longest common line subsequence with `b`, and the lines of `b` that are not. */
export function lineDiff(a: string, b: string): { removed: string[]; added: string[] } {
  const x = a.split("\n");
  const y = b.split("\n");
  const table: number[][] = Array.from({ length: x.length + 1 }, () => new Array<number>(y.length + 1).fill(0));
  for (let i = x.length - 1; i >= 0; i--) {
    for (let j = y.length - 1; j >= 0; j--) {
      table[i][j] = x[i] === y[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const removed: string[] = [];
  const added: string[] = [];
  let i = 0;
  let j = 0;
  while (i < x.length && j < y.length) {
    if (x[i] === y[j]) {
      i++;
      j++;
    } else if (table[i + 1][j] >= table[i][j + 1]) removed.push(x[i++]);
    else added.push(y[j++]);
  }
  while (i < x.length) removed.push(x[i++]);
  while (j < y.length) added.push(y[j++]);
  return { removed, added };
}
