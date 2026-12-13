import type { Candidate } from "../candidates/types";

export const loaders: Record<string, () => Promise<Candidate>> = {
  tiptap: () => import("../candidates/tiptap").then((m) => m.tiptap),
  codemirror: () => import("../candidates/codemirror").then((m) => m.codemirror),
  textarea: () => import("../candidates/textarea").then((m) => m.textarea),
};
