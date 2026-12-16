import { afterEach, describe, expect, it } from "vitest";
import { setViewport } from "./viewport";

afterEach(async () => {
  await setViewport(640, 480);
});

describe("setViewport", () => {
  it("returns after the resize event of the window", async () => {
    let resizes = 0;
    const count = () => (resizes += 1);
    window.addEventListener("resize", count);
    try {
      await setViewport(700, 500);
      expect([window.innerWidth, window.innerHeight]).toEqual([700, 500]);
      expect(resizes).toBe(1);
    } finally {
      window.removeEventListener("resize", count);
    }
  });

  it("returns at once for the size the window has, which sends no event", async () => {
    await setViewport(700, 500);
    await setViewport(700, 500);
    expect([window.innerWidth, window.innerHeight]).toEqual([700, 500]);
  });
});
