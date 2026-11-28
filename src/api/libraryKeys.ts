// ./src/api/libraryKeys.ts
/** The key a library selection is remembered under between `librarySelect` and `checkSpace` / `planAdd` (the ids the Add games wizard ticks). */
import type { LibrarySelectItem } from "./types";

export const LIBRARY_KEY_PREFIX = "lib:";

/** `lib:<game>` for the default parts, `lib:<game>:<title ids>` when exact parts were chosen. */
export function selectionKey(item: LibrarySelectItem): string {
  return item.titleIds && item.titleIds.length > 0 ? `${LIBRARY_KEY_PREFIX}${item.applicationId}:${[...item.titleIds].sort().join(",")}` : `${LIBRARY_KEY_PREFIX}${item.applicationId}`;
}

export function isLibraryKey(id: string): boolean {
  return id.startsWith(LIBRARY_KEY_PREFIX);
}
