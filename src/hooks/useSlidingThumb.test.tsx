// @vitest-environment jsdom
// ./src/hooks/useSlidingThumb.test.tsx
/** The thumb of a segmented control: measured from the chosen option, moved when the choice changes, and absent where nothing can be measured. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { Segmented } from "../components/kit/Segmented";
import { placeThumb } from "./useSlidingThumb";

function Choice({ value }: { value: "a" | "b" }) {
  return (
    <Segmented role="radiogroup" aria-label="choice">
      {(["a", "b"] as const).map((id, index) => (
        <button key={id} type="button" role="radio" aria-checked={value === id} data-left={String(index * 80 + 3)} data-width="76">
          {id}
        </button>
      ))}
    </Segmented>
  );
}

let frames: Array<() => void> = [];

beforeEach(() => {
  frames = [];
  const read = (name: string) =>
    function (this: HTMLElement) {
      return Number(this.getAttribute(name) ?? 0);
    };
  Object.defineProperty(HTMLElement.prototype, "offsetLeft", { configurable: true, get: read("data-left") });
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: read("data-width") });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 34 });
  Object.defineProperty(HTMLElement.prototype, "offsetTop", { configurable: true, get: () => 3 });
  vi.stubGlobal("requestAnimationFrame", (callback: () => void) => {
    frames.push(callback);
    return frames.length;
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  for (const name of ["offsetLeft", "offsetWidth", "offsetHeight", "offsetTop"]) delete (HTMLElement.prototype as unknown as Record<string, unknown>)[name];
});

describe("useSlidingThumb", () => {
  it("puts the thumb under the chosen option and moves it when the choice changes", () => {
    const { container, rerender } = render(<Choice value="a" />);
    const control = container.querySelector(".segmented") as HTMLElement;
    expect(control.dataset.thumb).toBe("ready");
    expect(control.style.getPropertyValue("--thumb-x")).toBe("3px");
    expect(control.style.getPropertyValue("--thumb-w")).toBe("76px");
    expect(control.dataset.settled).toBeUndefined();
    act(() => frames.splice(0).forEach((frame) => frame()));
    expect(control.dataset.settled).toBe("true");
    rerender(<Choice value="b" />);
    expect(control.style.getPropertyValue("--thumb-x")).toBe("83px");
  });

  it("places nothing when the chosen option has no size (hidden, or no layout)", () => {
    const control = document.createElement("div");
    control.innerHTML = '<button aria-pressed="true">x</button>';
    expect(placeThumb(control)).toBe(false);
    expect(control.dataset.thumb).toBeUndefined();
  });
});
