// ./src/lib/recents.ts
/**
 * The palette's recent entries: only the ids of commands (never a path, a key or a card's contents), kept in this window's local storage, and only
 * ever used to put a few commands first when the box is empty. Storage that is blocked just means nothing is remembered.
 */
const KEY = "ssm.palette.recent";
const LIMIT = 6;

export function loadRecents(): string[] {
  try {
    const parsed: unknown = JSON.parse(
      window.localStorage.getItem(KEY) ?? "[]",
    );
    return Array.isArray(parsed)
      ? parsed
          .filter((entry): entry is string => typeof entry === "string")
          .slice(0, LIMIT)
      : [];
  } catch {
    return [];
  }
}

export function pushRecent(current: readonly string[], id: string): string[] {
  const next = [id, ...current.filter((item) => item !== id)].slice(0, LIMIT);
  try {
    window.localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* not remembered */
  }
  return next;
}
