// ./src/lib/nativeWindow.test.ts
import { describe, expect, it } from "vitest";
import { MIN_WINDOW, fitWindowSize, isWindowSize, restoreWindowSize, watchWindowSize, windowKind } from "./nativeWindow";

describe("the remembered window size", () => {
  it("knows a real size from anything else", () => {
    expect(isWindowSize({ width: 1400, height: 900 })).toBe(true);
    expect(isWindowSize({ width: 0, height: 900 })).toBe(false);
    expect(isWindowSize({ width: "1400", height: 900 })).toBe(false);
    expect(isWindowSize(null)).toBe(false);
    expect(isWindowSize({ width: Number.NaN, height: 900 })).toBe(false);
  });

  it("never opens smaller than the app's least, and never bigger than the screen", () => {
    expect(fitWindowSize({ width: 800, height: 400 }, null)).toEqual(MIN_WINDOW);
    expect(fitWindowSize({ width: 5000, height: 3000 }, { width: 1920, height: 1080 })).toEqual({ width: 1920, height: 1080 });
    expect(fitWindowSize({ width: 1500.6, height: 900.2 }, { width: 1920, height: 1080 })).toEqual({ width: 1501, height: 900 });
    // A screen smaller than the least still gets the least: the window is never made unusable.
    expect(fitWindowSize({ width: 1300, height: 700 }, { width: 1000, height: 600 })).toEqual(MIN_WINDOW);
  });

  it("does nothing where there is no Tauri window", async () => {
    expect(windowKind()).toBe("none");
    expect(await restoreWindowSize()).toBe(false);
    const stop = await watchWindowSize();
    expect(() => stop()).not.toThrow();
  });
});
