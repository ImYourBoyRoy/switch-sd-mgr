// ./src/hooks/useNavIndicator.ts
/**
 * The sliding pill behind the current sidebar row (docs/UX.md 8.18). One element lives inside the navigation; this hook measures the current row
 * (`aria-current="page"`) against that navigation and writes the answer as two CSS variables (`--nav-y`, `--nav-h`) on it, so the stylesheet moves the pill with a
 * transform. It measures before the first paint (no pill sliding in from the corner), re-measures when the current row changes, when the list changes shape
 * (`layoutKey`), when the window or the text size changes, and when the list scrolls, and it only switches the transition on one frame after the first placement.
 * Without layout (a collapsed menu, the test environment) it writes nothing and the rows keep their own current-row look.
 */
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";

export interface IndicatorBox {
  y: number;
  h: number;
}

/** Where the current row sits inside the navigation, or null when there is no current row or the navigation is not on screen (a collapsed menu). */
export function measureIndicator(nav: HTMLElement): IndicatorBox | null {
  const item = nav.querySelector<HTMLElement>('[aria-current="page"]');
  if (!item) return null;
  const outer = nav.getBoundingClientRect();
  const inner = item.getBoundingClientRect();
  if (inner.height === 0) return null; // not laid out: a collapsed menu, or no layout at all (the test environment)
  return { y: Math.round((inner.top - outer.top) * 100) / 100, h: Math.round(inner.height * 100) / 100 };
}

/** Writes a measured box to the navigation. Returns whether it was the first placement. */
export function placeIndicator(nav: HTMLElement, box: IndicatorBox | null): boolean {
  if (!box) {
    delete nav.dataset.indicator;
    return false;
  }
  nav.style.setProperty("--nav-y", `${box.y}px`);
  nav.style.setProperty("--nav-h", `${box.h}px`);
  const first = nav.dataset.indicator !== "ready";
  nav.dataset.indicator = "ready";
  return first;
}

/** `active` is the current screen; `layoutKey` changes when rows appear or disappear (the Waiting list row) or the menu opens, so the pill is measured again. */
export function useNavIndicator<T extends HTMLElement>(active: string, layoutKey: string | number = ""): React.RefObject<T | null> {
  const ref = useRef<T>(null);
  const measure = useCallback(() => {
    const nav = ref.current;
    if (!nav) return;
    const first = placeIndicator(nav, measureIndicator(nav));
    // The first placement is instant; the slide is switched on a frame later so the pill never travels in from the corner.
    if (first && typeof requestAnimationFrame === "function") {
      requestAnimationFrame(() => {
        if (ref.current) ref.current.dataset.settled = "true";
      });
    }
  }, []);
  useLayoutEffect(() => {
    measure();
  }, [active, layoutKey, measure]);
  useEffect(() => {
    const nav = ref.current;
    if (!nav) return;
    let frame = 0;
    const later = () => {
      if (typeof requestAnimationFrame !== "function") return measure();
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    };
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(later) : null;
    observer?.observe(nav);
    window.addEventListener("resize", later);
    nav.addEventListener("scroll", later, { capture: true, passive: true });
    void document.fonts?.ready.then(later);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", later);
      nav.removeEventListener("scroll", later, { capture: true });
      if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
    };
  }, [measure]);
  return ref;
}
