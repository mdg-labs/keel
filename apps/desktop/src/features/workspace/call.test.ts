import { describe, expect, it } from "vitest";
import { call } from "./call";

describe("call", () => {
  it("passes a result through", async () => {
    expect(await call(Promise.resolve({ status: "ok", data: 3 } as const))).toEqual({
      ok: true,
      data: 3,
    });
  });

  it("turns the core's typed error into its message, and marks a read-only workspace", async () => {
    const refused = await call(
      Promise.resolve({
        status: "error",
        error: { kind: "validation", message: "invalid: the title is empty" },
      } as const),
    );
    expect(refused).toEqual({
      ok: false,
      failure: { message: "invalid: the title is empty", readOnly: false },
    });

    const readOnly = await call(
      Promise.resolve({
        status: "error",
        error: { kind: "read_only", doc_version: 9, supported: 2, message: "newer" },
      } as const),
    );
    expect(readOnly).toEqual({ ok: false, failure: { message: "newer", readOnly: true } });
  });

  it("treats an error that is not an object with a kind as a framework failure", async () => {
    for (const error of ["command nope not found", { message: "no kind" }, { kind: 3 }, null]) {
      const outcome = await call(
        Promise.resolve({ status: "error", error } as unknown as {
          status: "error";
          error: never;
        }),
      );
      expect(outcome.ok).toBe(false);
      if (!outcome.ok) {
        expect(outcome.failure.message).toMatch(/^The app could not run the command: /);
        expect(outcome.failure.readOnly).toBe(false);
      }
    }
  });

  it("turns a rejected promise into a failure", async () => {
    const outcome = await call(Promise.reject(new Error("gone")));
    expect(outcome).toEqual({
      ok: false,
      failure: { message: "The command did not finish: Error: gone", readOnly: false },
    });
  });
});
