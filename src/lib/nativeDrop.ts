// ./src/lib/nativeDrop.ts
/**
 * Dropping files or a folder on the window. The Tauri webview reports a drop as plain paths and cannot say which is a folder, so a path is told apart by its name: a game file ends
 * in .nsp, .nsz, .xci or .xcz; a name with no file ending is a folder; anything else (a picture, an archive) is something the app has no use for here, and a drop made only of those
 * shows nothing at all (an overlay that promised an add it cannot do would be a lie). What a drop can do with the engine it already has: offer a folder as a game folder of the library.
 */
import type { LibraryFolderEdit } from "../api/types";

export const GAME_FILE_ENDINGS = ["nsp", "nsz", "xci", "xcz"] as const;

export interface DropKinds {
  /** Game files, by their path. */
  games: string[];
  /** Paths with no file ending: taken for folders (the engine is asked, and says so if one is not). */
  folders: string[];
  /** Anything else: not used. */
  other: string[];
}

export type DropEvent = { type: "enter"; paths: string[] } | { type: "over" } | { type: "drop"; paths: string[] } | { type: "leave" };

/** Starts listening; resolves to the call that stops it. */
export type DropSource = (handler: (event: DropEvent) => void) => Promise<() => void>;

const segments = (path: string) => path.split(/[\\/]/).filter(Boolean);

/** The last part of a path ("Zelda.nsp"). */
export function baseName(path: string): string {
  return segments(path).pop() ?? path;
}

/** The file ending of a name in lower case ("nsp"), or "" when it has none. A trailing number after a dot ("Games 2.0") is not an ending. */
export function endingOf(name: string): string {
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return "";
  const ending = name.slice(dot + 1).toLowerCase();
  return /^[a-z][a-z0-9]{0,4}$/.test(ending) ? ending : "";
}

export function classifyDrop(paths: readonly string[]): DropKinds {
  const kinds: DropKinds = { games: [], folders: [], other: [] };
  for (const path of paths) {
    const ending = endingOf(baseName(path));
    if ((GAME_FILE_ENDINGS as readonly string[]).includes(ending)) kinds.games.push(path);
    else if (ending === "") kinds.folders.push(path);
    else kinds.other.push(path);
  }
  return kinds;
}

/** True when a drop has something the app can offer to do (so the overlay may appear). */
export function canHandleDrop(kinds: DropKinds): boolean {
  return kinds.games.length > 0 || kinds.folders.length > 0;
}

/** The folder a path sits in, written the same way as the path itself (Windows paths keep their backslashes). Null for a path with no folder above it. */
export function parentOf(path: string): string | null {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  if (cut <= 0) return null;
  const parent = path.slice(0, cut);
  return /^[A-Za-z]:$/.test(parent) ? `${parent}${path[cut]}` : parent;
}

/** A path without the separator at its end ("/games/" is "/games"; a drive root such as "C:\\" stays as it is). */
export function trimEnd(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  return trimmed === "" || /^[A-Za-z]:$/.test(trimmed) ? path : trimmed;
}

const normal = (path: string) => path.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();

/** The folders a drop offers: each dropped folder, and the folder every dropped game file sits in; each once, in the order met. */
export function foldersToOffer(kinds: DropKinds): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  const add = (path: string | null) => {
    if (!path || seen.has(normal(path))) return;
    seen.add(normal(path));
    out.push(path);
  };
  kinds.folders.forEach((path) => add(trimEnd(path)));
  kinds.games.forEach((path) => add(parentOf(path)));
  return out;
}

/** The list of game folders with these paths added (each named after its own folder, made unique) and the ones already in the list left out. `added` says which were new. */
export function withFolders(current: readonly LibraryFolderEdit[], paths: readonly string[]): { folders: LibraryFolderEdit[]; added: string[]; already: string[] } {
  const folders = [...current];
  const added: string[] = [];
  const already: string[] = [];
  for (const path of paths) {
    if (folders.some((f) => normal(f.path) === normal(path))) {
      already.push(path);
      continue;
    }
    const base = baseName(path);
    let label = base;
    for (let n = 2; folders.some((f) => f.label.toLowerCase() === label.toLowerCase()); n += 1) label = `${base} ${n}`;
    const priority = folders.reduce((most, f) => Math.max(most, f.priority), 0) + 1;
    folders.push({ label, path, purpose: "games", enabled: true, priority });
    added.push(path);
  }
  return { folders, added, already };
}

/** The Tauri webview's drag and drop, as a `DropSource`. Does nothing (and never throws) where there is no Tauri window, such as the browser preview. */
export const tauriDropSource: DropSource = async (handler) => {
  try {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    const stop = await getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "drop") handler({ type: payload.type, paths: payload.paths });
      else handler({ type: payload.type });
    });
    return stop;
  } catch {
    return () => undefined;
  }
};
