// ./src/lib/gamesCheckRequest.ts
/**
 * "Check my games" from the command palette. The palette only MOVES AROUND: it asks for the check's first window ("what it does, how long it takes") to be opened on the
 * Games screen, and nothing is read until the person presses Start there. The request is a plain module (the palette lives outside the screens): it waits a few seconds for
 * the screen to appear, then is forgotten, so an old request never opens a window by surprise.
 */

const WAIT_MS = 4000;
let askedAt: number | null = null;
const listeners = new Set<() => void>();

/** True while a request is waiting for a screen to take it. */
export function gamesCheckRequested(now = Date.now()): boolean {
  return askedAt !== null && now - askedAt < WAIT_MS;
}

/** The screen that opens the window calls this: true once, for the request that was made. */
export function takeGamesCheckRequest(now = Date.now()): boolean {
  const asked = gamesCheckRequested(now);
  askedAt = null;
  return asked;
}

/** Asks for the window; screens that are already shown hear it at once. */
export function requestGamesCheck(): void {
  askedAt = Date.now();
  [...listeners].forEach((listener) => listener());
}

/** Listens for requests (and hears one that is already waiting). Returns the call that stops listening. */
export function subscribeGamesCheck(listener: () => void): () => void {
  listeners.add(listener);
  if (gamesCheckRequested()) listener();
  return () => {
    listeners.delete(listener);
  };
}
