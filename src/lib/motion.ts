// ./src/lib/motion.ts
/**
 * What the motion layer asks of the browser, in one place (docs/UX.md 8.18): is motion allowed, and the few numbers the script side of an animation shares
 * with the stylesheet. It is written to degrade to "no motion": where `window.matchMedia` does not exist (the test environment) or the person asked for
 * reduced motion, and under the test runner, every hook that counts, slides or measures simply returns its final value at once.
 */

/** The query the whole app uses for "the person asked for less motion". */
export const REDUCED_MOTION_QUERY = "(prefers-reduced-motion: reduce)";

/** Mirrors `--motion-slow` and `--motion-base` in tokens.css, for the code that times a number rather than a style. */
export const MOTION_SLOW_MS = 380;
export const MOTION_BASE_MS = 240;

let testOverride: boolean | null = null;

/**
 * Tests only. Under the test runner motion is off by default (jsdom answers the media query and has animation frames, so without this every counting number would start at zero and
 * existing tests would read it): a test that wants to see the motion opts in with `true` and must put it back with `null`.
 */
export function forceMotionForTests(allowed: boolean | null): void {
  testOverride = allowed;
}

/** True when something may move: a browser that can answer the media query, and a person who has not asked for reduced motion. Never under the test runner unless a test asks. */
export function motionAllowed(): boolean {
  if (testOverride === false || (testOverride === null && import.meta.env.MODE === "test")) return false;
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  if (typeof requestAnimationFrame !== "function") return false;
  return !window.matchMedia(REDUCED_MOTION_QUERY).matches;
}

/** Calls `listener` whenever the person turns reduced motion on or off. Returns the way to stop listening. */
export function onMotionPreferenceChange(listener: () => void): () => void {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return () => undefined;
  const query = window.matchMedia(REDUCED_MOTION_QUERY);
  query.addEventListener?.("change", listener);
  return () => query.removeEventListener?.("change", listener);
}

/** A gentle ease-out (fast at first, settling at the end): the shape of `--ease` for numbers that count. */
export function easeOut(progress: number): number {
  const p = Math.min(1, Math.max(0, progress));
  return 1 - Math.pow(1 - p, 3.4);
}
