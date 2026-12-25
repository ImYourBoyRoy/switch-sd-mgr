// @vitest-environment jsdom
// ./src/components/kit/ScreenArrive.test.tsx
/**
 * The arrival of a screen plays once: its items stagger only while `data-arriving` is on (the first 900 ms), a re-render with new data never switches it back on, and a different screen
 * (a different key) arrives anew without losing a thing the person had on the old one's neighbours.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { Suspense } from "react";
import { ScreenArrive, ARRIVING_MS } from "./ScreenArrive";
import { ScreenSuspense } from "../../views/lazyScreens";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const arriving = (container: HTMLElement) => container.querySelector(".screen-arrive")?.getAttribute("data-arriving");

describe("ScreenArrive", () => {
  it("staggers its items for the first moments only", () => {
    const { container } = render(<ScreenArrive>content</ScreenArrive>);
    expect(arriving(container)).toBe("true");
    act(() => void vi.advanceTimersByTime(ARRIVING_MS - 50));
    expect(arriving(container)).toBe("true");
    act(() => void vi.advanceTimersByTime(100));
    expect(arriving(container)).toBeNull();
  });

  it("does not play again when the screen re-renders with new data (a refresh, a filter, Look again)", () => {
    const { container, rerender } = render(<ScreenArrive>one</ScreenArrive>);
    act(() => void vi.advanceTimersByTime(ARRIVING_MS + 10));
    rerender(<ScreenArrive>two</ScreenArrive>);
    rerender(<ScreenArrive>three</ScreenArrive>);
    expect(arriving(container)).toBeNull();
    expect(container.textContent).toBe("three");
  });
});

describe("ScreenSuspense", () => {
  it("keys the arrival by the screen: another screen is a new arrival, the same screen is not", () => {
    const { container, rerender } = render(<ScreenSuspense screen="homebrew">a</ScreenSuspense>);
    const first = container.querySelector(".screen-arrive");
    act(() => void vi.advanceTimersByTime(ARRIVING_MS + 10));
    rerender(<ScreenSuspense screen="homebrew">b</ScreenSuspense>);
    expect(container.querySelector(".screen-arrive")).toBe(first);
    expect(arriving(container)).toBeNull();
    rerender(<ScreenSuspense screen="boot">c</ScreenSuspense>);
    expect(container.querySelector(".screen-arrive")).not.toBe(first);
    expect(arriving(container)).toBe("true");
  });

  it("shows no animated box while the screen is still being fetched", () => {
    const never = new Promise<never>(() => undefined);
    function Waiting(): never {
      throw never;
    }
    const { container } = render(
      <Suspense fallback={null}>
        <ScreenSuspense screen="x">
          <Waiting />
        </ScreenSuspense>
      </Suspense>,
    );
    expect(container.querySelector(".screen-arrive")).toBeNull();
  });
});
