import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, renderHook } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import type { Command_Deserialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { EditedItemKey, useItemEdits } from "./use-item-edits";

const mutateAsync = vi.fn<(edit: Command_Deserialize) => Promise<unknown>>();

vi.mock("@/lib/use-core", () => ({
  useCoreCommand: () => ({ mutateAsync, isPending: false }),
}));

/** A command whose answer the test gives later. */
function held() {
  let succeed: () => void = () => {};
  let fail: (message: string) => void = () => {};
  const promise = new Promise<unknown>((resolve, reject) => {
    succeed = () => resolve({});
    fail = (message) => reject(CoreError.keel({ kind: "validation", message }));
  });
  return { promise, succeed, fail };
}

const edit = (priority: "high" | "low"): Command_Deserialize => ({
  type: "update_item",
  id: "i1",
  priority: { type: "set", value: priority },
});

afterEach(async () => {
  await cleanup();
  mutateAsync.mockReset();
  vi.restoreAllMocks();
});

describe("useItemEdits", () => {
  it("keeps the message of a failed edit under its field and returns false", async () => {
    mutateAsync.mockRejectedValueOnce(CoreError.keel({ kind: "validation", message: "invalid: nope" }));
    const { result, act } = await renderHook(() => useItemEdits());
    let accepted = true;
    await act(async () => {
      accepted = await result.current.run("priority", edit("high"));
    });
    expect(accepted).toBe(false);
    expect(result.current.errors.priority).toBe("invalid: nope");
  });

  it("clears the message of a field when it is edited again", async () => {
    mutateAsync.mockRejectedValueOnce(CoreError.keel({ kind: "validation", message: "invalid: nope" }));
    mutateAsync.mockResolvedValueOnce({});
    const { result, act } = await renderHook(() => useItemEdits());
    await act(async () => {
      await result.current.run("priority", edit("high"));
    });
    await act(async () => {
      await result.current.run("priority", edit("low"));
    });
    expect(result.current.errors.priority).toBeUndefined();
  });

  it("shows no error for an earlier edit of a field that fails after a later one succeeded", async () => {
    const first = held();
    const second = held();
    mutateAsync.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { result, act } = await renderHook(() => useItemEdits());
    const results: boolean[] = [];
    await act(async () => {
      const earlier = result.current.run("priority", edit("high"));
      const later = result.current.run("priority", edit("low"));
      second.succeed();
      results.push(await later);
      first.fail("invalid: too late");
      results.push(await earlier);
    });
    expect(results).toEqual([true, false]);
    expect(result.current.errors.priority).toBeUndefined();
  });

  it("keeps the error of the newest edit of a field when an earlier one fails after it", async () => {
    const first = held();
    const second = held();
    mutateAsync.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { result, act } = await renderHook(() => useItemEdits());
    const results: boolean[] = [];
    await act(async () => {
      const earlier = result.current.run("priority", edit("high"));
      const later = result.current.run("priority", edit("low"));
      second.fail("invalid: newest");
      results.push(await later);
      first.fail("invalid: oldest");
      results.push(await earlier);
    });
    expect(results).toEqual([false, false]);
    expect(result.current.errors.priority).toBe("invalid: newest");
  });

  it("keeps the errors of different fields apart", async () => {
    const first = held();
    const second = held();
    mutateAsync.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { result, act } = await renderHook(() => useItemEdits());
    await act(async () => {
      const priority = result.current.run("priority", edit("high"));
      const status = result.current.run("status", { type: "set_status", id: "i1", status: "s1" });
      second.succeed();
      await status;
      first.fail("invalid: priority");
      await priority;
    });
    expect(result.current.errors.priority).toBe("invalid: priority");
    expect(result.current.errors.status).toBeUndefined();
  });
});

const InPanel = ({ children }: { children: ReactNode }) => (
  <EditedItemKey.Provider value="KEEL-1">{children}</EditedItemKey.Provider>
);

describe("useItemEdits once its editors are gone", () => {
  const refusal = CoreError.keel({ kind: "validation", message: "invalid: nope" });
  const said = () => vi.spyOn(toastManager, "add").mockReturnValue("toast");
  const titles = (add: ReturnType<typeof said>) => add.mock.calls.map(([toast]) => toast.title);
  const rename = (title: string): Command_Deserialize => ({ type: "update_item", id: "i1", title });

  it("says neither a chosen value whose refusal was on show nor a typed one that was sent again", async () => {
    const add = said();
    mutateAsync.mockRejectedValueOnce(refusal).mockRejectedValueOnce(refusal).mockResolvedValueOnce({});
    const { result, act, unmount } = await renderHook(() => useItemEdits(), { wrapper: InPanel });
    await act(async () => {
      await result.current.run("priority", edit("high"));
      await result.current.run("title", rename("first"));
      await result.current.run("title", rename("second"));
    });
    await unmount();
    expect(add).not.toHaveBeenCalled();
  });

  it("says that it is not known whether a change was saved when the core cannot tell", async () => {
    const add = said();
    mutateAsync.mockRejectedValueOnce(
      CoreError.keel({ kind: "outcome_unknown", message: "storage: not known" }),
    );
    const { result, act, unmount } = await renderHook(() => useItemEdits(), { wrapper: InPanel });
    await act(async () => {
      await result.current.run("title", rename("A title"));
    });
    expect(add).not.toHaveBeenCalled();
    await unmount();
    expect(titles(add)).toEqual(["It is not known whether the change to the title of KEEL-1 was saved"]);
  });

  it("says nothing of an earlier edit that fails after a later one of its field was sent", async () => {
    const add = said();
    const first = held();
    mutateAsync.mockReturnValueOnce(first.promise).mockResolvedValueOnce({});
    const { result, unmount } = await renderHook(() => useItemEdits(), { wrapper: InPanel });
    const earlier = result.current.run("priority", edit("high"));
    const later = result.current.run("priority", edit("low"));
    await later;
    await unmount();
    first.fail("invalid: too late");
    expect(await earlier).toBe(false);
    expect(add).not.toHaveBeenCalled();
  });

  it("says nothing where no item key is provided", async () => {
    const add = said();
    const first = held();
    mutateAsync.mockReturnValueOnce(first.promise);
    const { result, unmount } = await renderHook(() => useItemEdits());
    const refused = result.current.run("priority", edit("high"));
    await unmount();
    first.fail("invalid: too late");
    expect(await refused).toBe(false);
    expect(add).not.toHaveBeenCalled();
  });
});
