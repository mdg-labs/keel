import type { Candidate } from "../candidates/types";

export const loaders: Record<string, () => Promise<Candidate>> = {
  codemirror: () => import("../candidates/codemirror").then((m) => m.codemirror),
};
