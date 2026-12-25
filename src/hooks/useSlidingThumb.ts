// ./src/hooks/useSlidingThumb.ts
/**
 * The thumb of a segmented control (docs/UX.md 8.18): one tinted pill that slides under the chosen option. The pill is the control's own `::before`; this hook only
 * measures the chosen option (`aria-pressed`, `aria-checked` or `aria-selected` is "true") and writes where it is (`--thumb-x`, `--thumb-y`, `--thumb-w`, `--thumb-h`)
 * on the control. It measures after every render of the component that owns the control (the choice is state of that component), once more when the control is
 * resized, and it switches the slide on one frame after the first placement. A control it cannot measure (hidden, or no layout as in the test environment) carries
 * no `data-thumb`, so the chosen option paints itself exactly as before.
 */
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";

const CHOSEN = '[aria-pressed="true"], [aria-checked="true"], [aria-selected="true"]';

/** Writes where the chosen option is. Returns whether this was the first placement. */
export function placeThumb(control: HTMLElement): boolean {
  const chosen = control.querySelector<HTMLElement>(CHOSEN);
  if (!chosen || chosen.offsetWidth === 0) {
    delete control.dataset.thumb;
    return false;
  }
  const style = control.style;
  style.setProperty("--thumb-x", `${chosen.offsetLeft}px`);
  style.setProperty("--thumb-y", `${chosen.offsetTop}px`);
  style.setProperty("--thumb-w", `${chosen.offsetWidth}px`);
  style.setProperty("--thumb-h", `${chosen.offsetHeight}px`);
  const first = control.dataset.thumb !== "ready";
  control.dataset.thumb = "ready";
  return first;
}

export function useSlidingThumb<T extends HTMLElement>(): React.RefObject<T | null> {
  const ref = useRef<T>(null);
  const place = useCallback(() => {
    const control = ref.current;
    if (!control) return;
    if (placeThumb(control) && typeof requestAnimationFrame === "function") {
      requestAnimationFrame(() => {
        if (ref.current) ref.current.dataset.settled = "true";
      });
    }
  }, []);
  // After every render: the chosen option is state of the component that owns the control.
  useLayoutEffect(place);
  useEffect(() => {
    const control = ref.current;
    if (!control || typeof ResizeObserver !== "function") return;
    const observer = new ResizeObserver(place);
    observer.observe(control);
    return () => observer.disconnect();
  }, [place]);
  return ref;
}
