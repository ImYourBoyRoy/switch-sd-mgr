// ./src/lib/gamesIntent.ts
/**
 * "Open the Games screen like this": another screen (Card health) moves the person to Games and asks for one thing to be on screen when it arrives (the Archived list).
 * Like the palette's request for the games check, it only MOVES AROUND: the screen takes the request once, shows what was asked and nothing is changed or read by it.
 * A plain module (the sender lives outside the Games screen): a request waits a few seconds for the screen to appear, then is forgotten, so an old one never changes the
 * screen by surprise.
 */

export type GamesIntent = "archived";

const WAIT_MS = 8000;
let asked: { intent: GamesIntent; at: number } | null = null;
const listeners = new Set<() => void>();

/** What is waiting for a screen to take it, or null. */
export function waitingGamesIntent(now = Date.now()): GamesIntent | null {
  return asked !== null && now - asked.at < WAIT_MS ? asked.intent : null;
}

/** The Games screen calls this: the intent that was asked for, once. */
export function takeGamesIntent(now = Date.now()): GamesIntent | null {
  const waiting = waitingGamesIntent(now);
  asked = null;
  return waiting;
}

/** Asks for the Games screen to show something; a Games screen that is already open hears it at once. */
export function requestGamesIntent(intent: GamesIntent): void {
  asked = { intent, at: Date.now() };
  [...listeners].forEach((listener) => listener());
}

/** Listens for requests (and hears one that is already waiting). Returns the call that stops listening. */
export function subscribeGamesIntent(listener: () => void): () => void {
  listeners.add(listener);
  if (waitingGamesIntent() !== null) listener();
  return () => {
    listeners.delete(listener);
  };
}
