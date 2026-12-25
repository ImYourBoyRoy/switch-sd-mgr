// ./src/hooks/useCountUp.ts
/**
 * A number that counts to its value: about `--motion-slow` the first time it is shown, a little quicker when it changes later (it eases from where it is
 * to the new value, never restarts from zero). It returns the final value at once, with no frame loop at all, wherever motion is not allowed: no
 * `window.matchMedia` (the test environment), reduced motion, or no animation frames. So a test, a screen reader and a person who asked for less motion
 * all read the real number on the first render. Time based, so a window that was hidden lands on the value the moment it is visible again.
 */
import { useEffect, useRef, useState } from "react";
import { easeOut, MOTION_BASE_MS, MOTION_SLOW_MS, motionAllowed } from "../lib/motion";

export interface CountUpOptions {
  /** How long the first count takes (default: the slow motion duration). */
  first?: number;
  /** How long a later change takes (default: the base motion duration). */
  change?: number;
}

export function useCountUp(target: number, options: CountUpOptions = {}): number {
  const { first = MOTION_SLOW_MS, change = MOTION_BASE_MS } = options;
  // The first render shows the real number unless there will be a count to show.
  const [shown, setShown] = useState(() => (motionAllowed() ? 0 : target));
  const current = useRef(shown);
  const started = useRef(false);
  useEffect(() => {
    const duration = started.current ? change : first;
    if (!Number.isFinite(target) || !motionAllowed() || current.current === target || duration <= 0) {
      current.current = target;
      started.current = true;
      setShown(target);
      return;
    }
    const from = current.current;
    const begin = performance.now();
    let frame = 0;
    const tick = (now: number) => {
      const progress = Math.min(1, (now - begin) / duration);
      current.current = progress >= 1 ? target : from + (target - from) * easeOut(progress);
      setShown(current.current);
      if (progress < 1) frame = requestAnimationFrame(tick);
      else started.current = true;
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [target, first, change]);
  return shown;
}
