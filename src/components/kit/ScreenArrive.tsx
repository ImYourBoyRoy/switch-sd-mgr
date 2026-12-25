// ./src/components/kit/ScreenArrive.tsx
/**
 * The arrival of a screen (docs/UX.md 8.18): the screen travels in a short way along the sidebar's axis and fades in, and for a moment afterwards its tiles, cards
 * and rows arrive one after another (the stylesheet staggers them with `:nth-child`, no script per item). It is mounted by the screen's own Suspense boundary, so
 * it appears together with the screen's content (a screen still being fetched never shows an empty animated box) and it is keyed by the screen, so a refresh,
 * a filter or "Look again" inside a screen never replays it. `data-arriving` is the one switch for the stagger: it is on for the first moments only, then removed, so a row
 * that appears later (a refresh, a scroll in a long list) does not animate.
 */
import { useEffect, useRef } from "react";
import type { ReactNode } from "react";

/** How long after a screen mounts its items still arrive with a stagger (the longest entrance is about 450 ms). */
export const ARRIVING_MS = 900;

export function ScreenArrive({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = ref.current;
    const timer = window.setTimeout(() => node?.removeAttribute("data-arriving"), ARRIVING_MS);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div className="screen-arrive" data-arriving="true" ref={ref}>
      {children}
    </div>
  );
}
