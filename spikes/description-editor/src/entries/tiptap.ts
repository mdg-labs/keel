import type { Candidate } from "../candidates/types";

export const loaders: Record<string, () => Promise<Candidate>> = {
  tiptap: () => import("../candidates/tiptap").then((m) => m.tiptap),
};
