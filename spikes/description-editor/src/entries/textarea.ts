import type { Candidate } from "../candidates/types";

export const loaders: Record<string, () => Promise<Candidate>> = {
  textarea: () => import("../candidates/textarea").then((m) => m.textarea),
};
