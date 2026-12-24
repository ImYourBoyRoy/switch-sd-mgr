// @vitest-environment jsdom
// ./src/noZoom.test.ts
/** The page never zooms: Ctrl + wheel, Ctrl + plus/minus/zero and pinch gestures are cancelled; plain scrolling and typing are left alone. */
import { afterEach, describe, expect, it } from "vitest";
import { blockPageZoom } from "./noZoom";

let stop: (() => void) | null = null;
afterEach(() => stop?.());

const cancelled = (event: Event) => {
  window.dispatchEvent(event);
  return event.defaultPrevented;
};

describe("blockPageZoom", () => {
  it("cancels Ctrl + wheel but not a plain wheel", () => {
    stop = blockPageZoom();
    expect(cancelled(new WheelEvent("wheel", { ctrlKey: true, cancelable: true }))).toBe(true);
    expect(cancelled(new WheelEvent("wheel", { cancelable: true }))).toBe(false);
  });

  it("cancels Ctrl with plus, minus and zero, and leaves other keys alone", () => {
    stop = blockPageZoom();
    for (const key of ["+", "=", "-", "0"]) expect(cancelled(new KeyboardEvent("keydown", { key, ctrlKey: true, cancelable: true })), key).toBe(true);
    expect(cancelled(new KeyboardEvent("keydown", { key: "a", ctrlKey: true, cancelable: true }))).toBe(false);
    expect(cancelled(new KeyboardEvent("keydown", { key: "-", cancelable: true }))).toBe(false);
  });

  it("cancels pinch gestures, and stops when told to", () => {
    stop = blockPageZoom();
    expect(cancelled(new Event("gesturestart", { cancelable: true }))).toBe(true);
    stop();
    expect(cancelled(new Event("gesturestart", { cancelable: true }))).toBe(false);
    stop = null;
  });
});
