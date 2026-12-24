// ./src/api/mockFolderContents.ts
/**
 * What is inside one made-up games folder, for the folder manager's Contents window (`?mock=1` and the tests). It answers the way
 * core/libraryfolders.rs does: rows grouped by game (the game, its update, then its extras), games ordered by name, size or newest version, files the scan
 * could not identify last with a plain reason, filters and words that narrow the rows, totals that follow, and paging. Deterministic; all names are made up.
 */
import type { MockGame } from "./mockLibrary";
import type { FolderContentFilter, FolderContentRow, FolderContentSort, FolderContents, FolderContentsQuery, LibraryFolder } from "./types";

const GB = 1_000_000_000;
const MB = 1_000_000;

/** Free and total space of the drive a made-up folder is on (the second one is nearly full, so a low-space look shows). */
export const MOCK_DRIVE: Record<string, { free: number; total: number } | undefined> = {
  "Games on my server": { free: 412 * GB, total: 2000 * GB },
  "Old downloads": { free: 6 * GB, total: 500 * GB },
  "Firmware downloads": { free: 112 * GB, total: 2000 * GB },
};

/** The rows a folder holds: one per title (a game, its update, each extra), then a few files the scan could not identify (first folder only, so the others stay simple). */
export function folderRows(games: readonly MockGame[], label: string, root: string, withUnrecognised: boolean): FolderContentRow[] {
  const rows: FolderContentRow[] = [];
  games.forEach((game, index) => {
    if (!game.folders.includes(label)) return;
    // Some games sit at the top of the folder, the rest in a folder named after the game.
    const dir = index % 3 === 0 ? "" : game.name;
    const add = (kind: "base" | "update" | "extra", part: { titleId: string; version: number; sizeBytes: number; name?: string }) => {
      const compressed = index % 7 === 0;
      const file = `${game.name} [${part.titleId.toUpperCase()}][v${part.version}]${kind === "base" ? "" : kind === "update" ? " (update)" : " (extra)"}.${compressed ? "nsz" : "nsp"}`;
      const relative = dir ? `${dir}/${file}` : file;
      rows.push({
        path: `${root}/${relative}`,
        relative,
        file,
        dir,
        kind,
        applicationId: game.id,
        titleId: part.titleId,
        version: part.version,
        versionLabel: kind === "base" ? game.displayVersion : undefined,
        name: game.name,
        label: game.name,
        partName: kind === "extra" ? part.name : undefined,
        sizeBytes: part.sizeBytes,
        fileSizeBytes: part.sizeBytes,
        titlesInFile: 1,
        compressed,
        damaged: kind === "base" && game.damaged,
        reason: kind === "base" && game.damaged ? "damaged" : undefined,
        problem: kind === "base" && game.damaged ? "hash mismatch in section 2" : undefined,
      });
    };
    if (game.base) add("base", game.base);
    if (game.update) add("update", game.update);
    for (const extra of game.extras) add("extra", extra);
  });
  if (withUnrecognised) {
    const other = (file: string, size: number, reason: "damaged" | "needs_keys" | "not_a_game", problem: string, dir = "Misc"): FolderContentRow => ({ path: `${root}/${dir}/${file}`, relative: `${dir}/${file}`, file, dir, kind: "unrecognised", label: file, sizeBytes: size, fileSizeBytes: size, titlesInFile: 0, compressed: false, damaged: reason === "damaged", reason, problem });
    rows.push(other("Readme from a friend.nsp", 4 * MB, "not_a_game", "no game, update or extra content in this package"), other("Birthday party.xci", Math.round(1.8 * GB), "needs_keys", "the game's key is not in your key file"), other("Half a download.nsp", Math.round(0.9 * GB), "damaged", "the file ends early"));
  }
  return rows;
}

const wordsOf = (text: string) => text.toLowerCase().split(/\s+/).filter(Boolean);

const matchesFilter = (row: FolderContentRow, filter: FolderContentFilter) => filter === "all" || (filter === "games" ? row.kind === "base" : filter === "updates" ? row.kind === "update" : filter === "extras" ? row.kind === "extra" : row.kind === "unrecognised");

/** Answers `libraryFolderContents` from rows already built. `folder` is the manager's row for this folder. */
export function answerContents(folder: LibraryFolder, all: readonly FolderContentRow[], query: Omit<FolderContentsQuery, "folder">): FolderContents {
  const filter = query.filter ?? "all";
  const sort: FolderContentSort = query.sort ?? "name";
  const words = wordsOf(query.query ?? "");
  const files = new Map<string, FolderContentRow>();
  for (const row of all) files.set(row.path, row);
  const counts = {
    rows: all.length,
    files: files.size,
    games: all.filter((r) => r.kind === "base").length,
    updates: all.filter((r) => r.kind === "update").length,
    extras: all.filter((r) => r.kind === "extra").length,
    unrecognised: all.filter((r) => r.kind === "unrecognised").length,
    damaged: [...files.values()].filter((r) => r.damaged).length,
  };
  const sizeBytes = [...files.values()].reduce((sum, r) => sum + r.fileSizeBytes, 0);
  const hit = all.filter((row) => matchesFilter(row, filter) && words.every((w) => `${row.label} ${row.titleId ?? ""} ${row.applicationId ?? ""} ${row.file} ${row.relative}`.toLowerCase().includes(w)));
  const matchedFiles = new Map<string, FolderContentRow>();
  for (const row of hit) matchedFiles.set(row.path, row);
  // Games keep their rows together; unrecognised files come last, by file name.
  const groups = new Map<string, FolderContentRow[]>();
  const loose: FolderContentRow[] = [];
  for (const row of hit) {
    if (row.kind === "unrecognised" || !row.applicationId) loose.push(row);
    else groups.set(row.applicationId, [...(groups.get(row.applicationId) ?? []), row]);
  }
  const rank = { base: 0, update: 1, extra: 2, unrecognised: 3 } as const;
  const total = (rows: FolderContentRow[]) => rows.reduce((sum, r) => sum + r.sizeBytes, 0);
  const newest = (rows: FolderContentRow[]) => Math.max(...rows.map((r) => r.version ?? 0));
  const ordered = [...groups.values()]
    .map((rows) => [...rows].sort((a, b) => rank[a.kind] - rank[b.kind] || (a.titleId ?? "").localeCompare(b.titleId ?? "")))
    .sort((a, b) => (sort === "size" ? total(b) - total(a) : sort === "version" ? newest(b) - newest(a) : 0) || a[0].label.localeCompare(b[0].label) || (a[0].applicationId ?? "").localeCompare(b[0].applicationId ?? ""));
  const rows = [...ordered.flat(), ...loose.sort((a, b) => a.file.localeCompare(b.file))];
  const limit = Math.min(20_000, query.limit && query.limit > 0 ? query.limit : 1000);
  const offset = Math.max(0, query.offset ?? 0);
  return { folder, counts, sizeBytes, matched: rows.length, matchedBytes: [...matchedFiles.values()].reduce((sum, r) => sum + r.fileSizeBytes, 0), offset, limit, rows: rows.slice(offset, offset + limit) };
}
