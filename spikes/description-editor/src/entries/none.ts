import type { Candidate } from "../candidates/types";

export const loaders: Record<string, () => Promise<Candidate>> = {};
