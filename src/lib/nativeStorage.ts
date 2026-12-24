// ./src/lib/nativeStorage.ts
/**
 * Remembered screen choices (a sort order, a filter chip, the list or pictures view). Every value lives under one versioned key, `ssm.ui.<name>.v1`, as JSON, so a change in
 * what a value means can move to `.v2` and never read an old shape. Nothing here may ever break a screen: storage that is blocked, full or missing (a private window, a test, the
 * server) simply means "not remembered", and a stored value that is not the shape the screen expects is ignored.
 */

export const REMEMBER_PREFIX = "ssm.ui.";

/** The storage key of a remembered value: `ssm.ui.gamesSort.v1`. */
export function rememberKey(name: string): string {
  return `${REMEMBER_PREFIX}${name}.v1`;
}

function store(): Storage | null {
  try {
    if (typeof window === "undefined") return null;
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

/** The remembered value, or `initial` when there is none, storage is blocked, the text is not JSON, or `valid` says it is not the right shape. */
export function readRemembered<T>(name: string, initial: T, valid?: (value: unknown) => value is T): T {
  const storage = store();
  if (!storage) return initial;
  try {
    const raw = storage.getItem(rememberKey(name));
    if (raw === null) return initial;
    const parsed: unknown = JSON.parse(raw);
    if (valid && !valid(parsed)) return initial;
    return parsed as T;
  } catch {
    return initial;
  }
}

/** Remembers a value. Returns false when it could not be kept (blocked or full storage): the screen carries on, the choice is just not kept. */
export function writeRemembered(name: string, value: unknown): boolean {
  const storage = store();
  if (!storage) return false;
  try {
    storage.setItem(rememberKey(name), JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

/** Forgets one remembered value. */
export function forgetRemembered(name: string): void {
  try {
    store()?.removeItem(rememberKey(name));
  } catch {
    /* nothing to forget */
  }
}

/** A validator for "one of these words": `oneOf(["name", "size"])`. */
export function oneOf<T extends string>(allowed: readonly T[]): (value: unknown) => value is T {
  return (value): value is T => typeof value === "string" && (allowed as readonly string[]).includes(value);
}
