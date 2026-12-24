// @vitest-environment jsdom
// ./src/lib/nativeStorage.test.ts
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { forgetRemembered, oneOf, readRemembered, rememberKey, writeRemembered } from "./nativeStorage";

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe("remembered values", () => {
  it("lives under one versioned key, ssm.ui.<name>.v1", () => {
    expect(rememberKey("gamesSort")).toBe("ssm.ui.gamesSort.v1");
    expect(writeRemembered("gamesSort", "size")).toBe(true);
    expect(window.localStorage.getItem("ssm.ui.gamesSort.v1")).toBe('"size"');
    expect(readRemembered("gamesSort", "name")).toBe("size");
  });

  it("gives the first value when nothing is remembered, and forgets on request", () => {
    expect(readRemembered("nothing", 7)).toBe(7);
    writeRemembered("nothing", 9);
    forgetRemembered("nothing");
    expect(readRemembered("nothing", 7)).toBe(7);
  });

  it("ignores text that is not JSON and a value that is not the shape the screen expects", () => {
    window.localStorage.setItem(rememberKey("broken"), "{not json");
    expect(readRemembered("broken", "x")).toBe("x");
    writeRemembered("sort", "sideways");
    expect(readRemembered("sort", "name", oneOf(["name", "size"] as const))).toBe("name");
    writeRemembered("sort", "size");
    expect(readRemembered("sort", "name", oneOf(["name", "size"] as const))).toBe("size");
  });

  it("never throws where storage is blocked or full: the choice is just not kept", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("full");
    });
    expect(readRemembered("a", "fallback")).toBe("fallback");
    expect(writeRemembered("a", 1)).toBe(false);
    expect(() => forgetRemembered("a")).not.toThrow();
  });
});
