// ./src/lib/motionRoot.ts
/**
 * The two small listeners the motion layer needs once for the whole window (docs/UX.md 8.18), written so the stylesheet does the moving:
 *  - `data-hidden` on `<html>` while the window is not visible (`document.visibilityState`), which the stylesheet turns into `animation-play-state: paused` for every
 *    animation that repeats, so nothing runs behind a minimised or covered window;
 *  - the pointer spotlight: ONE delegated `pointermove` listener, throttled to one write per animation frame, that tells the interactive tile under the pointer where
 *    the pointer is (`--mx`, `--my`, in pixels from the tile's top left). The soft light itself is a CSS gradient. It does nothing for a touch screen (no fine pointer) or when
 *    the person asked for reduced motion.
 */
import { motionAllowed } from "./motion";

/** The tiles that carry the spotlight: the ones that can be pressed, and the hero of a screen. Every part is also written in `src/styles/motion-screens.css`. */
export const SPOTLIGHT_PARTS = ['.stat-tile[data-open="true"]', ".game-tile", ".starter-choice-card", ".summary-panel"] as const;
export const SPOTLIGHT_SELECTOR = SPOTLIGHT_PARTS.join(", ");

function hasFinePointer(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(hover: hover) and (pointer: fine)").matches;
}

/** Installs both listeners. Returns the function that removes them. */
export function installMotionRoot(doc: Document = document): () => void {
  const root = doc.documentElement;
  const syncVisibility = () => root.toggleAttribute("data-hidden", doc.visibilityState === "hidden");
  syncVisibility();
  doc.addEventListener("visibilitychange", syncVisibility);

  let frame = 0;
  let pending: { target: Element; x: number; y: number } | null = null;
  const flush = () => {
    frame = 0;
    if (!pending) return;
    const { target, x, y } = pending;
    pending = null;
    const box = target.getBoundingClientRect();
    const element = target as HTMLElement;
    element.style.setProperty("--mx", `${Math.round(x - box.left)}px`);
    element.style.setProperty("--my", `${Math.round(y - box.top)}px`);
  };
  const onMove = (event: PointerEvent) => {
    if (event.pointerType === "touch" || !hasFinePointer() || !motionAllowed()) return;
    const target = event.target instanceof Element ? event.target.closest(SPOTLIGHT_SELECTOR) : null;
    if (!target) return;
    pending = { target, x: event.clientX, y: event.clientY };
    if (frame === 0) frame = requestAnimationFrame(flush);
  };
  doc.addEventListener("pointermove", onMove, { passive: true });

  return () => {
    doc.removeEventListener("visibilitychange", syncVisibility);
    doc.removeEventListener("pointermove", onMove);
    if (frame !== 0) cancelAnimationFrame(frame);
    root.removeAttribute("data-hidden");
  };
}
