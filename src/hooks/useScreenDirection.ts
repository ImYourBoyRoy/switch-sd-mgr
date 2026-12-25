// ./src/hooks/useScreenDirection.ts
/**
 * Which way a new screen travels in (docs/UX.md 8.18): the sidebar order decides. Going down the list the new screen rises from below ("down"); going up the
 * list it settles from above ("up"). A screen that is not in the list, or the same one, keeps the last direction. Pure, so it is easy to test.
 */
import { useState } from "react";

export type ScreenDirection = "down" | "up";

/** The order of the sidebar, top to bottom: the card home, the two things to keep current, the games, the care of the card, the waiting list, then Settings and Help. */
export const SCREEN_ORDER: readonly string[] = ["mysd", "homebrew", "boot", "system", "games", "makeroom", "cardhealth", "backups", "clone", "queue", "settings", "help"];

export function screenDirection(from: string, to: string, previous: ScreenDirection = "down", order: readonly string[] = SCREEN_ORDER): ScreenDirection {
  const a = order.indexOf(from);
  const b = order.indexOf(to);
  if (a < 0 || b < 0 || a === b) return previous;
  return b > a ? "down" : "up";
}

/** The direction of the last change of `screen`, worked out while rendering (no extra pass, so the new screen already carries it when it mounts). */
export function useScreenDirection(screen: string): ScreenDirection {
  const [state, setState] = useState<{ screen: string; direction: ScreenDirection }>({ screen, direction: "down" });
  if (state.screen !== screen) {
    const next = { screen, direction: screenDirection(state.screen, screen, state.direction) };
    setState(next);
    return next.direction;
  }
  return state.direction;
}
