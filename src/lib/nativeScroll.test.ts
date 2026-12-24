// @vitest-environment jsdom
// ./src/lib/nativeScroll.test.ts
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { forgetAllScroll, recallScroll, rememberScroll, restoreScroll, scrollKey } from "./nativeScroll";

beforeEach(() => {
  forgetAllScroll();
  vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

function box(total: number, view: number): HTMLElement {
  const el = document.createElement("div");
  Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => total.valueOf() });
  Object.defineProperty(el, "clientHeight", { configurable: true, value: view });
  let top = 0;
  Object.defineProperty(el, "scrollTop", { configurable: true, get: () => top, set: (v: number) => (top = v) });
  return el;
}

describe("scroll memory", () => {
  it("is kept per screen and per card, and forgets a position back at the top", () => {
    expect(scrollKey("games", "card-a")).not.toBe(scrollKey("games", "card-b"));
    expect(scrollKey("games", null)).toBe("games|");
    rememberScroll(scrollKey("games", "card-a"), 420.4);
    expect(recallScroll(scrollKey("games", "card-a"))).toBe(420);
    expect(recallScroll(scrollKey("games", "card-b"))).toBe(0);
    rememberScroll(scrollKey("games", "card-a"), 0);
    expect(recallScroll(scrollKey("games", "card-a"))).toBe(0);
  });
});

describe("coming back to a position", () => {
  it("scrolls as soon as the page is tall enough and then stops", () => {
    const el = box(2000, 600);
    const done = vi.fn();
    restoreScroll(el, 500, done);
    vi.advanceTimersByTime(40);
    expect(el.scrollTop).toBe(500);
    expect(done).toHaveBeenCalledTimes(1);
  });

  it("waits while a screen that loads on demand is still short, and gives up at the end of the page after its time", () => {
    const el = box(600, 600);
    const done = vi.fn();
    restoreScroll(el, 500, done, 300);
    vi.advanceTimersByTime(100);
    expect(done).not.toHaveBeenCalled();
    Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => 900 });
    vi.advanceTimersByTime(40);
    expect(el.scrollTop).toBe(0);
    expect(done).not.toHaveBeenCalled();
    vi.advanceTimersByTime(400);
    expect(el.scrollTop).toBe(300);
    expect(done).toHaveBeenCalledTimes(1);
  });

  it("stops at once when the person scrolls or types, and never scrolls from the top", () => {
    const el = box(600, 600);
    const done = vi.fn();
    restoreScroll(el, 500, done);
    el.dispatchEvent(new Event("wheel"));
    expect(done).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(2000);
    expect(el.scrollTop).toBe(0);
    const again = vi.fn();
    restoreScroll(el, 0, again);
    expect(again).toHaveBeenCalledTimes(1);
  });
});
