// @vitest-environment jsdom
// ./src/hooks/useCountUp.test.tsx
/**
 * A number that counts up must never get in the way of a test, a screen reader or a person who asked for less motion: under the test runner, with no `matchMedia` or with reduced
 * motion it is the final value on the very first render. Where motion is allowed it starts at zero, passes through the middle, lands exactly, and eases from where it is on a change.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import { useCountUp } from "./useCountUp";
import { CountUp } from "../components/kit/CountUp";
import { forceMotionForTests } from "../lib/motion";

let now = 0;
let queue: Array<(time: number) => void> = [];

/** A clock and a frame loop the test drives by hand. */
function installFrames() {
  now = 0;
  queue = [];
  vi.spyOn(performance, "now").mockImplementation(() => now);
  vi.stubGlobal("requestAnimationFrame", (callback: (time: number) => void) => {
    queue.push(callback);
    return queue.length;
  });
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
}

function advance(ms: number) {
  act(() => {
    now += ms;
    const run = queue;
    queue = [];
    for (const callback of run) callback(now);
  });
}

function mockMatchMedia(reduce: boolean) {
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: reduce && query.includes("reduce"), addEventListener: () => undefined, removeEventListener: () => undefined }));
}

beforeEach(() => installFrames());
afterEach(() => {
  cleanup();
  forceMotionForTests(null);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("useCountUp", () => {
  it("is the final value on the first render under the test runner, however the browser answers", () => {
    const { result } = renderHook(() => useCountUp(42));
    expect(result.current).toBe(42);
    expect(queue).toHaveLength(0);
  });

  it("is the final value on the first render where there is no matchMedia at all", () => {
    forceMotionForTests(true);
    vi.stubGlobal("matchMedia", undefined); // a webview that cannot answer the media query
    const { result } = renderHook(() => useCountUp(42));
    expect(result.current).toBe(42);
    expect(queue).toHaveLength(0);
  });

  it("is the final value on the first render when the person asked for reduced motion", () => {
    forceMotionForTests(true);
    mockMatchMedia(true);
    const { result, rerender } = renderHook(({ value }) => useCountUp(value), { initialProps: { value: 7 } });
    expect(result.current).toBe(7);
    rerender({ value: 9 });
    expect(result.current).toBe(9);
    expect(queue).toHaveLength(0);
  });

  it("counts from zero to the value when motion is allowed, and lands exactly", () => {
    forceMotionForTests(true);
    mockMatchMedia(false);
    const { result } = renderHook(() => useCountUp(100));
    expect(result.current).toBe(0);
    advance(100);
    expect(result.current).toBeGreaterThan(0);
    expect(result.current).toBeLessThan(100);
    advance(400);
    expect(result.current).toBe(100);
  });

  it("eases from where it is to a later value instead of starting again from zero", () => {
    forceMotionForTests(true);
    mockMatchMedia(false);
    const { result, rerender } = renderHook(({ value }) => useCountUp(value), { initialProps: { value: 50 } });
    advance(500);
    expect(result.current).toBe(50);
    rerender({ value: 80 });
    advance(30);
    expect(result.current).toBeGreaterThanOrEqual(50);
    expect(result.current).toBeLessThanOrEqual(80);
    advance(400);
    expect(result.current).toBe(80);
  });
});

describe("CountUp", () => {
  it("renders one plain text node with the real value under jsdom", () => {
    render(<CountUp value={3} />);
    expect(screen.getByText("3")).toBeTruthy();
    expect(document.querySelector("[aria-hidden]")).toBeNull();
  });

  it("keeps the final text for a screen reader while the digits move, then holds one plain node", () => {
    forceMotionForTests(true);
    mockMatchMedia(false);
    const { container } = render(<CountUp value={12} format={(n) => `${Math.round(n)} games`} />);
    const moving = container.querySelector('[aria-hidden="true"]');
    expect(moving?.textContent).toBe("0 games");
    expect(container.querySelector(".sr-only")?.textContent).toBe("12 games");
    advance(500);
    expect(container.querySelector("[aria-hidden]")).toBeNull();
    expect(container.textContent).toBe("12 games");
  });
});
