import { MutationObserver, onlineManager } from "@tanstack/react-query";
import { afterEach, describe, expect, it } from "vitest";
import { createQueryClient } from "./query-client";

afterEach(() => {
  onlineManager.setOnline(true);
});

describe("the query client", () => {
  it("does not wait for the network, for queries or for mutations", () => {
    const defaults = createQueryClient().getDefaultOptions();
    expect(defaults.queries?.networkMode).toBe("always");
    expect(defaults.mutations?.networkMode).toBe("always");
  });

  it("runs a query and a mutation while the system is offline", async () => {
    onlineManager.setOnline(false);
    const client = createQueryClient();
    await expect(
      client.fetchQuery({ queryKey: ["core", "x"], queryFn: async () => "answer" }),
    ).resolves.toBe("answer");
    const mutation = new MutationObserver(client, { mutationFn: async () => "done" });
    await expect(mutation.mutate()).resolves.toBe("done");
  });
});
