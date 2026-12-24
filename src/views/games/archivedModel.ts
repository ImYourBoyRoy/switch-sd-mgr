// ./src/views/games/archivedModel.ts
/**
 * The archived games, joined with the game folders (pure, no engine call). The console remembers an archived game (its entry, and often its update and
 * add-ons) but the files are gone. The game library (the person's own folders, which can be network shares) may hold them: this file says, per game and in
 * words, what the folders hold, what is missing and whether "Install again" can run. It uses only what the engine says: a library row (`libraryList` with
 * the card, so the row also says which parts "Add" would bring and how big they are) and the folders' own state (`libraryFolders`). Never a guess.
 */
import { t } from "../../i18n";
import type { Game, GamePart, LibraryFolder, LibraryFolders, LibraryGame, StorageKind } from "../../api/types";
import { formatBytes } from "../../api/format";
import { numberWords, partWords } from "./versionWords";

/** What the console remembers of one archived game: its entry for the game, and for an update and add-ons when it lists them. */
export interface Remembered {
  base: GamePart | undefined;
  update: GamePart | undefined;
  extras: GamePart[];
  /** Where the console keeps the entry: the game's own part (an install again goes there), else the first part, else the memory card. */
  storage: StorageKind;
}

export function rememberedOf(game: Game): Remembered {
  const base = game.parts.find((p) => p.kind === "base");
  const update = game.parts.find((p) => p.kind === "update");
  const extras = game.parts.filter((p) => p.kind === "extra");
  const first = base ?? game.parts[0];
  const storage = first ? first.storage : game.storage === "console" ? "console" : "card";
  return { base, update, extras, storage };
}

const and = (items: string[]) => (items.length <= 1 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")}${t("archived.join.and")}${items[items.length - 1]}`);

/** "the game, an update (Release 3) and 3 add-ons": what the console remembers, in the words the rest of the app uses. */
export function rememberedWords(game: Game): string {
  const r = rememberedOf(game);
  const items: string[] = [t("archived.part.game")];
  if (r.update) items.push(t("archived.part.update", { version: partWords(r.update) }));
  if (r.extras.length > 0) items.push(t("archived.part.extras", { count: r.extras.length }));
  return and(items);
}

/** The state of the game folders as far as an install again cares: which can be used, whether any was ever looked through, which cannot be reached. */
export interface FolderFacts {
  /** The folders of games that are switched on. */
  folders: LibraryFolder[];
  /** At least one of them has been looked through (the engine holds an index for it). */
  scanned: boolean;
  /** Folders that did not answer just now (the engine's own word). */
  offline: string[];
}

const isOffline = (f: LibraryFolder) => f.reachable === false || f.state === "unreachable";

export function folderFacts(folders: LibraryFolders | null): FolderFacts {
  const games = (folders?.folders ?? []).filter((f) => f.purpose === "games" && f.enabled);
  return { folders: games, scanned: games.some((f) => f.state === "ready" || f.lastScan !== null), offline: games.filter(isOffline).map((f) => f.label) };
}

export type MatchKind =
  /** Not asked yet. */
  | "checking"
  /** The call failed (the library could not be read just now). */
  | "unknown"
  | "no_folders"
  | "not_scanned"
  /** Nothing for it in the folders. */
  | "missing"
  /** Only an update or add-ons, not the game itself. */
  | "parts_only"
  | "damaged"
  /** Every folder that holds it did not answer just now. */
  | "unreachable"
  /** The game is there, but something the console remembers is not (or only an older update). */
  | "partial"
  | "complete";

export interface ArchivedMatch {
  kind: MatchKind;
  /** "Install again" can run: the folders hold the game and can be reached. */
  installable: boolean;
  /** What the install would copy. */
  bytes: number;
  /** The folders the files are in (labels). */
  folders: string[];
  /** Folders that cannot be reached (those holding the files, or, when nothing was found, all of them). */
  offline: string[];
  /** What the folders hold, in the order the sentence says them. */
  found: { game: boolean; update?: { version: number; older: boolean }; extras: number; extrasWanted: number };
  /** What the console remembers that the folders do not have. */
  missing: { update: boolean; extras: number };
}

const NONE = { game: false, extras: 0, extrasWanted: 0 } as const;

export const blank = (kind: MatchKind, extra: Partial<ArchivedMatch> = {}): ArchivedMatch => ({ kind, installable: false, bytes: 0, folders: [], offline: [], found: { ...NONE }, missing: { update: false, extras: 0 }, ...extra });

/** The title id of a game's update: the application id with its last three digits 800 (the same for every version of the update). */
const updateIdOf = (applicationId: string) => `${applicationId.slice(0, 13)}800`.toLowerCase();

/** The parts the folders bring: the engine's own list when the row was compared with the card, else what the row's counts allow. */
function brought(game: Game, row: LibraryGame) {
  const r = rememberedOf(game);
  const ids = row.card ? new Set(row.card.addTitleIds.map((id) => id.toLowerCase())) : null;
  const wanted = r.extras.map((p) => p.titleId.toLowerCase());
  const updateId = (r.update?.titleId ?? updateIdOf(game.id)).toLowerCase();
  const inFolders = row.update ? { version: row.update.version, older: r.update !== undefined && row.update.version < r.update.version } : undefined;
  const update = ids ? (ids.has(updateId) ? inFolders : undefined) : inFolders;
  const extrasHave = ids ? wanted.filter((id) => ids.has(id)).length : Math.min(row.extras.have, wanted.length);
  // Every extra the folders bring, including ones the console did not list: they come along with the game.
  const extrasAll = ids ? [...ids].filter((id) => id !== game.id.toLowerCase() && id !== updateId).length : row.extras.have;
  return { r, update, extrasHave, extrasAll, wanted: wanted.length };
}

/**
 * What the folders hold of one archived game. `row` is the game's library row (undefined: no folder has anything for it), `facts` the folders' state,
 * `truncated` that the library list was cut short (a game not in it may still be there: said as "unknown", never as "not in your folders").
 */
export function matchOf(game: Game, row: LibraryGame | undefined, facts: FolderFacts, truncated = false): ArchivedMatch {
  if (facts.folders.length === 0) return blank("no_folders");
  if (!row) {
    if (!facts.scanned) return blank("not_scanned");
    if (truncated) return blank("unknown");
    return blank("missing", { offline: facts.offline });
  }
  const holders = row.folders;
  const offlineHolders = holders.filter((label) => facts.offline.includes(label));
  const base = { folders: holders, bytes: row.card?.addBytes ?? row.sizeBytes };
  if (holders.length > 0 && offlineHolders.length === holders.length) return blank("unreachable", { ...base, offline: offlineHolders });
  if (row.card?.cantAdd === "damaged" || (!row.card && row.tags.includes("damaged") && row.base === undefined)) return blank("damaged", base);
  const { r, update, extrasHave, extrasAll, wanted } = brought(game, row);
  if (!row.base || row.card?.cantAdd === "no_game") {
    return blank("parts_only", { ...base, found: { game: false, update: row.update ? { version: row.update.version, older: r.update !== undefined && row.update.version < r.update.version } : undefined, extras: row.extras.have, extrasWanted: wanted } });
  }
  const missing = { update: r.update !== undefined && update === undefined, extras: Math.max(0, wanted - extrasHave) };
  const complete = missing.extras === 0 && !missing.update && update?.older !== true;
  return { kind: complete ? "complete" : "partial", installable: true, bytes: base.bytes, folders: holders, offline: offlineHolders, found: { game: true, update, extras: complete ? extrasAll : extrasHave, extrasWanted: wanted }, missing };
}

/** "the game, its update and 3 add-ons": what an install again brings back, from what the folders hold. */
export function foundWords(m: ArchivedMatch): string {
  const items: string[] = [];
  if (m.found.game) items.push(t("archived.part.game"));
  if (m.found.update) items.push(m.found.update.older ? t("archived.found.update.older", { version: numberWords("update", m.found.update.version) }) : t("archived.found.update"));
  if (m.found.extras > 0) items.push(m.kind === "complete" || m.found.extrasWanted === 0 ? t("archived.part.extras", { count: m.found.extras }) : t("archived.found.extras.some", { have: m.found.extras, want: m.found.extrasWanted }));
  return and(items);
}

/** What the console remembers that the folders lack: "its update and 2 add-ons" (empty when nothing is lacking). */
export function missingWords(m: ArchivedMatch): string {
  const items: string[] = [];
  if (m.missing.update) items.push(t("archived.missing.update"));
  if (m.missing.extras > 0) items.push(t("archived.part.extras", { count: m.missing.extras }));
  return and(items);
}

/** "NAS-Games" or "NAS-Games and Old downloads": how the sentences name folders. */
export const folderNames = (labels: string[]) => and(labels);

export type StatusTone = "good" | "accent" | "warn" | "neutral";

export interface StatusWords {
  tone: StatusTone;
  /** The one line (the chip). */
  line: string;
  /** A quiet second line: where the files are, what is missing, or why a folder matters. */
  note?: string;
  /** The one button this status offers, when it has one. */
  action?: "look" | "open_folders";
}

/** The library status of one archived game in plain words. */
export function statusWords(m: ArchivedMatch): StatusWords {
  const where = m.folders.length > 0 ? t("archived.status.in", { folders: folderNames(m.folders) }) : undefined;
  switch (m.kind) {
    case "checking":
      return { tone: "neutral", line: t("archived.status.checking") };
    case "unknown":
      return { tone: "neutral", line: t("archived.status.unknown") };
    case "no_folders":
      return { tone: "neutral", line: t("archived.status.no_folders"), action: "open_folders" };
    case "not_scanned":
      return { tone: "neutral", line: t("archived.status.not_scanned"), action: "look" };
    case "missing":
      return { tone: "neutral", line: t("archived.status.missing"), note: m.offline.length > 0 ? t("archived.status.missing.offline", { count: m.offline.length, folders: folderNames(m.offline) }) : undefined };
    case "damaged":
      return { tone: "warn", line: t("archived.status.damaged"), note: where };
    case "unreachable":
      return { tone: "warn", line: t("archived.status.unreachable", { count: m.offline.length, folders: folderNames(m.offline) }), note: t("archived.status.unreachable.note"), action: "open_folders" };
    case "parts_only": {
      const items: string[] = [];
      if (m.found.update) items.push(t("archived.part.update", { version: numberWords("update", m.found.update.version) }));
      if (m.found.extras > 0) items.push(t("archived.part.extras", { count: m.found.extras }));
      return { tone: "warn", line: t("archived.status.parts_only", { what: and(items) }), note: where };
    }
    case "partial": {
      const lacking = missingWords(m);
      return { tone: "accent", line: t("archived.status.found", { what: foundWords(m), size: formatBytes(m.bytes) }), note: [where, lacking ? t("archived.status.lacking", { what: lacking }) : undefined].filter(Boolean).join(" ") };
    }
    case "complete":
      return { tone: "good", line: t("archived.status.found", { what: foundWords(m), size: formatBytes(m.bytes) }), note: where };
  }
}

/** The games the folders can bring back, and how many of the others are left as they are (a choice may hold both). */
export function splitInstallable(games: readonly Game[], matches: ReadonlyMap<string, ArchivedMatch>): { ready: Game[]; left: number } {
  const ready = games.filter((g) => matches.get(g.id)?.installable === true);
  return { ready, left: games.length - ready.length };
}

export type Where = StorageKind;

/**
 * An install puts every new game in one storage (the engine plans one storage at a time: a game that is not on the card has no home of its own yet), so games
 * whose console entries live in different storages are installed in two steps, the memory card first.
 */
export function groupByStorage(games: readonly Game[]): Array<{ storage: Where; games: Game[] }> {
  const groups: Array<{ storage: Where; games: Game[] }> = [];
  for (const storage of ["card", "console"] as const) {
    const mine = games.filter((g) => rememberedOf(g).storage === storage);
    if (mine.length > 0) groups.push({ storage, games: mine });
  }
  return groups;
}

/** How many of the archived games can be brought back. */
export function readyCount(games: readonly Game[], matches: ReadonlyMap<string, ArchivedMatch>): number {
  return splitInstallable(games, matches).ready.length;
}
