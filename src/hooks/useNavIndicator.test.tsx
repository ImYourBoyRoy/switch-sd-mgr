// @vitest-environment jsdom
// ./src/hooks/useNavIndicator.test.tsx
/**
 * The sliding pill behind the current sidebar row: the hook measures the row marked `aria-current="page"` against the navigation and writes `--nav-y` and
 * `--nav-h`. jsdom has no layout, so each element reports the box its `data-top` and `data-height` attributes describe.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { measureIndicator, placeIndicator, useNavIndicator } from "./useNavIndicator";

function Nav({ active, extra = false }: { active: string; extra?: boolean }) {
  const ref = useNavIndicator<HTMLElement>(active, String(extra));
  return (
    <nav ref={ref} data-top="100" data-height="400" aria-label="main">
      {extra ? (
        <button type="button" data-top="136" data-height="36">
          extra
        </button>
      ) : null}
      {["a", "b", "c"].map((id, index) => (
        <button key={id} type="button" aria-current={active === id ? "page" : undefined} data-top={String(136 + (extra ? 36 : 0) + index * 40)} data-height="36">
          {id}
        </button>
      ))}
    </nav>
  );
}

let frames: Array<() => void> = [];

beforeEach(() => {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const top = Number(this.getAttribute("data-top") ?? 0);
    const height = Number(this.getAttribute("data-height") ?? 0);
    return { top, height, bottom: top + height, left: 0, right: 200, width: 200, x: 0, y: top, toJSON: () => ({}) };
  });
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (callback: () => void) => {
    frames.push(callback);
    return frames.length;
  });
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("measureIndicator and placeIndicator", () => {
  it("measures the current row against the navigation", () => {
    const { container } = render(<Nav active="b" />);
    const nav = container.querySelector("nav") as HTMLElement;
    expect(measureIndicator(nav)).toEqual({ y: 76, h: 36 });
  });

  it("finds nothing to place when no row is current or the navigation has no layout", () => {
    const { container } = render(<Nav active="none" />);
    expect(measureIndicator(container.querySelector("nav") as HTMLElement)).toBeNull();
    const hidden = document.createElement("nav");
    hidden.innerHTML = '<button aria-current="page">x</button>';
    expect(measureIndicator(hidden)).toBeNull();
  });

  it("writes the two variables, says whether it was the first placement, and clears itself when there is nothing to show", () => {
    const nav = document.createElement("nav");
    expect(placeIndicator(nav, { y: 10, h: 30 })).toBe(true);
    expect(nav.style.getPropertyValue("--nav-y")).toBe("10px");
    expect(nav.style.getPropertyValue("--nav-h")).toBe("30px");
    expect(nav.dataset.indicator).toBe("ready");
    expect(placeIndicator(nav, { y: 50, h: 30 })).toBe(false);
    placeIndicator(nav, null);
    expect(nav.dataset.indicator).toBeUndefined();
  });
});

describe("useNavIndicator", () => {
  it("places the pill on the current row before the first paint and turns the slide on a frame later", () => {
    const { container } = render(<Nav active="a" />);
    const nav = container.querySelector("nav") as HTMLElement;
    expect(nav.dataset.indicator).toBe("ready");
    expect(nav.style.getPropertyValue("--nav-y")).toBe("36px");
    expect(nav.dataset.settled).toBeUndefined();
    act(() => frames.splice(0).forEach((frame) => frame()));
    expect(nav.dataset.settled).toBe("true");
  });

  it("moves the pill when the current row changes, and when the list changes shape", () => {
    const { container, rerender } = render(<Nav active="a" />);
    const nav = container.querySelector("nav") as HTMLElement;
    rerender(<Nav active="c" />);
    expect(nav.style.getPropertyValue("--nav-y")).toBe("116px");
    rerender(<Nav active="c" extra />);
    expect(nav.style.getPropertyValue("--nav-y")).toBe("152px");
  });
});
