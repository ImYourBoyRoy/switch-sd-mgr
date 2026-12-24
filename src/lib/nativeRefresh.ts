// ./src/lib/nativeRefresh.ts
/**
 * "Look again" from the keyboard (F5 or Ctrl+R). A screen that can read itself again registers that action while it is shown (`usePageRefresh`); the shortcut runs the most recent
 * one. A screen with none leaves the shortcut to look for cards again (see `commands.ts`). A plain module, not React state: the keyboard layer is built outside the screens.
 */

const handlers: Array<{ id: symbol; run: () => void }> = [];

/** Registers the page's own refresh. Returns the call that removes it (a screen that is no longer shown). */
export function registerPageRefresh(run: () => void): () => void {
  const entry = { id: Symbol("refresh"), run };
  handlers.push(entry);
  return () => {
    const at = handlers.findIndex((h) => h.id === entry.id);
    if (at >= 0) handlers.splice(at, 1);
  };
}

/** Runs the page's refresh. False when no screen has one (the caller then does the next best thing). */
export function runPageRefresh(): boolean {
  const last = handlers[handlers.length - 1];
  if (!last) return false;
  last.run();
  return true;
}
