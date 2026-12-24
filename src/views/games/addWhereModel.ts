// ./src/views/games/addWhereModel.ts
/**
 * What the first step of Add games ("Where from") decides from the Game library's folders: which one button is the next step, which folders
 * still need to be looked through, and whether what was found is old. Pure, so the decision is tested without a screen.
 *
 * The engine knows a folder as ready (looked through), not looked through yet, paused or not reachable, and when it was last looked through.
 * It does not say that files changed since; the only hint of that is age (`STALE_AFTER_SECONDS`).
 */
import type { LibraryFolder } from "../../api/types";

/** A look-through older than this gets a gentle "look again if you added games" hint. */
export const STALE_AFTER_SECONDS = 7 * 24 * 3600;

export type WhereKind =
  /** No game folder in the list at all. */
  | "no_folders"
  /** Folders exist but none can be used now (all paused or not reachable). */
  | "unusable"
  /** Nothing is in the saved index yet: the first look comes first. */
  | "first_look"
  /** The index has games, but a usable folder was never looked through. */
  | "needs_look"
  /** Every usable folder was looked through. */
  | "ready";

export interface WhereState {
  kind: WhereKind;
  /** The next step: look through the folders (then choose), choose games, or nothing yet. */
  primary: "look" | "choose" | null;
  /** The quiet second action, when it makes sense. */
  secondary: "choose" | "look" | null;
  /** The folders that are on, not paused and can be reached. */
  usable: LibraryFolder[];
  /** The usable folders that were never looked through. */
  needing: LibraryFolder[];
  /** Whether the oldest look-through is old enough for the hint. */
  stale: boolean;
  /** Unix seconds of the oldest look-through among the ready folders; null when none has a time. */
  oldest: number | null;
}

/** A folder the app can read right now: on, and not reported unreachable. */
export const isUsable = (folder: LibraryFolder): boolean => folder.purpose === "games" && folder.enabled && folder.state !== "unreachable" && folder.reachable !== false;

export function whereState(folders: readonly LibraryFolder[], hasLibrary: boolean, now: number = Date.now() / 1000): WhereState {
  const games = folders.filter((f) => f.purpose === "games");
  const usable = games.filter(isUsable);
  const needing = usable.filter((f) => f.state === "not_scanned");
  const times = usable.filter((f) => f.state === "ready" && f.lastScan !== null).map((f) => f.lastScan as number);
  const oldest = times.length > 0 ? Math.min(...times) : null;
  const stale = oldest !== null && now - oldest > STALE_AFTER_SECONDS;
  const base = { usable, needing, stale, oldest };
  if (games.length === 0) return { ...base, kind: "no_folders", primary: null, secondary: null };
  if (usable.length === 0) return { ...base, kind: "unusable", primary: hasLibrary ? "choose" : null, secondary: null };
  if (!hasLibrary) return { ...base, kind: "first_look", primary: "look", secondary: null };
  if (needing.length > 0) return { ...base, kind: "needs_look", primary: "look", secondary: "choose" };
  return { ...base, kind: "ready", primary: "choose", secondary: "look" };
}
