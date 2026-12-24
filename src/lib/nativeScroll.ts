// ./src/lib/nativeScroll.ts
/**
 * Where each screen was scrolled to, for the content area. Kept in memory only (a scroll position means nothing once the files on the card changed, so it never outlives the session)
 * and keyed by screen AND card: coming back to the same screen on the same card puts the page where it was, another card starts at the top.
 */

const positions = new Map<string, number>();

export const scrollKey = (screen: string, scope: string | null | undefined): string => `${screen}|${scope ?? ""}`;

export function rememberScroll(key: string, top: number): void {
  if (top > 0) positions.set(key, Math.round(top));
  else positions.delete(key);
}

export function recallScroll(key: string): number {
  return positions.get(key) ?? 0;
}

export function forgetAllScroll(): void {
  positions.clear();
}

/**
 * Scrolls `element` to `top` once the page is tall enough to reach it (a screen that loads on demand draws a moment later), trying every frame for up to `timeoutMs`. Stops at once when the
 * person scrolls, clicks or types themselves. `done` is called when it stops for any reason. Returns the call that stops it early.
 */
export function restoreScroll(element: HTMLElement, top: number, done: () => void, timeoutMs = 1500): () => void {
  if (top <= 0) {
    done();
    return () => undefined;
  }
  let finished = false;
  let frame = 0;
  const started = Date.now();
  const events = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
  const stop = () => {
    if (finished) return;
    finished = true;
    window.cancelAnimationFrame(frame);
    for (const name of events) element.removeEventListener(name, stop);
    done();
  };
  const step = () => {
    if (finished) return;
    const reachable = element.scrollHeight - element.clientHeight;
    if (reachable >= top) {
      element.scrollTop = top;
      stop();
      return;
    }
    if (Date.now() - started >= timeoutMs) {
      element.scrollTop = Math.max(0, reachable);
      stop();
      return;
    }
    frame = window.requestAnimationFrame(step);
  };
  for (const name of events) element.addEventListener(name, stop, { passive: true });
  frame = window.requestAnimationFrame(step);
  return stop;
}
