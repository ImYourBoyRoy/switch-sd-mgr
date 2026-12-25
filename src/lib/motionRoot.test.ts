// @vitest-environment jsdom
// ./src/lib/motionRoot.test.ts
/** The window-wide motion listeners: the hidden-window switch, and the one delegated pointer listener behind the spotlight (frame throttled, tiles only, fine pointers only). */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { forceMotionForTests } from "./motion";
import { installMotionRoot } from "./motionRoot";

let frames: Array<() => void> = [];
let remove: () => void = () => undefined;

function fineMatchMedia(fine: boolean) {
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.includes("hover: hover") ? fine : false, addEventListener: () => undefined, removeEventListener: () => undefined }));
}

function pointer(target: Element, init: { clientX: number; clientY: number; pointerType?: string }) {
  const event = new MouseEvent("pointermove", { bubbles: true, clientX: init.clientX, clientY: init.clientY });
  Object.defineProperty(event, "pointerType", { value: init.pointerType ?? "mouse" });
  target.dispatchEvent(event);
}

beforeEach(() => {
  frames = [];
  forceMotionForTests(true);
  fineMatchMedia(true);
  vi.stubGlobal("requestAnimationFrame", (callback: () => void) => {
    frames.push(callback);
    return frames.length;
  });
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
  document.body.innerHTML = `<article class="stat-tile" data-open="true" id="tile"><p id="inner">x</p></article><p id="plain">y</p>`;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(() => ({ left: 100, top: 50, right: 300, bottom: 150, width: 200, height: 100, x: 100, y: 50, toJSON: () => ({}) }));
  remove = installMotionRoot(document);
});

afterEach(() => {
  remove();
  forceMotionForTests(null);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

describe("the hidden-window switch", () => {
  it("sets data-hidden on the root while the window is not visible and clears it when it is", () => {
    expect(document.documentElement.hasAttribute("data-hidden")).toBe(false);
    let state: DocumentVisibilityState = "hidden";
    vi.spyOn(document, "visibilityState", "get").mockImplementation(() => state);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.hasAttribute("data-hidden")).toBe(true);
    state = "visible";
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.hasAttribute("data-hidden")).toBe(false);
  });

  it("removes the attribute when the listeners are removed", () => {
    document.documentElement.setAttribute("data-hidden", "");
    remove();
    expect(document.documentElement.hasAttribute("data-hidden")).toBe(false);
    remove = installMotionRoot(document);
  });
});

describe("the pointer spotlight", () => {
  it("writes the pointer's place inside the tile, once per frame, even when the pointer is over something inside it", () => {
    const tile = document.getElementById("tile") as HTMLElement;
    pointer(document.getElementById("inner") as Element, { clientX: 130, clientY: 70 });
    pointer(document.getElementById("inner") as Element, { clientX: 160, clientY: 90 });
    expect(frames).toHaveLength(1);
    expect(tile.style.getPropertyValue("--mx")).toBe("");
    frames.splice(0).forEach((frame) => frame());
    expect(tile.style.getPropertyValue("--mx")).toBe("60px");
    expect(tile.style.getPropertyValue("--my")).toBe("40px");
  });

  it("ignores a pointer that is not over a tile, a touch, a coarse pointer and reduced motion", () => {
    pointer(document.getElementById("plain") as Element, { clientX: 5, clientY: 5 });
    pointer(document.getElementById("tile") as Element, { clientX: 150, clientY: 80, pointerType: "touch" });
    expect(frames).toHaveLength(0);
    fineMatchMedia(false);
    pointer(document.getElementById("tile") as Element, { clientX: 150, clientY: 80 });
    expect(frames).toHaveLength(0);
    fineMatchMedia(true);
    forceMotionForTests(false);
    pointer(document.getElementById("tile") as Element, { clientX: 150, clientY: 80 });
    expect(frames).toHaveLength(0);
  });
});
