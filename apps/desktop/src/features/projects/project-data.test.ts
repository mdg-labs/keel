import { describe, expect, it } from "vitest";
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { defaultWorkflow, refusedField, suggestKeyPrefix } from "./project-data";

function workflow(id: string, createdAt: number, deleted = false): Workflow_Serialize {
  return {
    id,
    name: id,
    statuses: [],
    transitions: null,
    audit: { created_at: createdAt, created_by: "u", updated_at: createdAt, updated_by: "u" },
    tombstone: deleted ? { deleted_at: 0, deleted_by: "u" } : null,
  };
}

function refusal(kind: "validation" | "storage", message: string): CoreError {
  return CoreError.keel({ kind, message });
}

describe("suggestKeyPrefix", () => {
  it.each([
    ["Keel", "KEEL"],
    ["Website", "WEBS"],
    ["Website redesign", "WR"],
    ["the big old rewrite of everything", "TBOR"],
    ["  Mobile   app  ", "MA"],
    ["Über", "BER"],
    ["Q3", ""],
    ["", ""],
    ["12345", ""],
    ["A", ""],
  ])("suggests %j as %j", (name, key) => {
    expect(suggestKeyPrefix(name)).toBe(key);
  });
});

describe("refusedField", () => {
  it.each([
    ["invalid: the title is empty", "name"],
    ["invalid: the title has 501 characters, more than 500", "name"],
    ['invalid: not a project key (2 to 10 uppercase ASCII letters): "K"', "key"],
    ['invalid: not a project key (2 to 10 uppercase ASCII letters): "AB1"', "key"],
    ["invalid: the key prefix KEEL is already used by a project", "key"],
    ["invalid: workflow 018f0000-0000-7000-8000-000000000009 does not exist or is deleted", "workflow"],
    ["invalid: the workspace has no live workflow to give the project", "workflow"],
    ["invalid: project 018f0000-0000-7000-8000-000000000009 is deleted", null],
    ["the title is empty", null],
  ])("places %j at %j", (message, field) => {
    expect(refusedField(refusal("validation", message))).toBe(field);
  });

  it("places no refusal that is not a validation one", () => {
    expect(refusedField(refusal("storage", "invalid: the title is empty"))).toBeNull();
  });
});

describe("defaultWorkflow", () => {
  it("is the oldest live workflow, the lowest ID among equals, and none without one", () => {
    expect(defaultWorkflow([])).toBeNull();
    expect(defaultWorkflow([workflow("a", 1, true)])).toBeNull();
    expect(defaultWorkflow([workflow("b", 9), workflow("a", 5, true), workflow("c", 7)])?.id).toBe("c");
    expect(defaultWorkflow([workflow("z", 4), workflow("m", 4)])?.id).toBe("m");
  });
});
