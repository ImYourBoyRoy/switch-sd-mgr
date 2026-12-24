// ./src/views/games/reinstall.ts
/**
 * Installing an archived part again, in place: the console keeps the entry of a game's update (or extras, or of a whole game) but its files are
 * gone. The person asked for exactly that part, so it is looked up in the game library by the title ids the card lists, never by name, and the
 * answer is either the selection to plan (the usual plan, confirm, apply and check follows) or the one reason the library cannot bring it back.
 * Pure of screens: it only talks to `GamesApi`, so it is unit tested.
 */
import type { GamesApi } from "../../api/gamesApi";
import { selectionKey } from "../../api/libraryKeys";
import type { Game, GamePart, LibrarySelectItem, StorageKind } from "../../api/types";

/** The update, the archived extras, or a whole archived game. */
export type ReinstallWhat = "update" | "extras" | "game";

/** Why the library cannot bring it back: no folder at all, folders never looked through, no file for it, a damaged file, or only an older version. */
export type ReinstallReason = "no_folders" | "not_scanned" | "not_in_folders" | "damaged" | "older";

export interface ReinstallFound {
  ok: true;
  /** The keys `planAdd` takes (the engine remembers what each stands for). */
  foundIds: string[];
  storage: StorageKind;
  /** Parts asked for that the folders do not have (or only an older one): they stay as they are. */
  left: number;
  /** How many parts the plan brings. */
  count: number;
}

export interface ReinstallBlocked {
  ok: false;
  reason: ReinstallReason;
  /** `older`: the newest version the folders hold and the version the console lists, as the engine's numbers. */
  libraryVersion?: number;
  consoleVersion?: number;
}

/** The archived parts a request is about (a whole archived game has no separate parts: the engine's default parts are used). */
export function archivedParts(game: Game, what: ReinstallWhat): GamePart[] {
  if (what === "update") return game.parts.filter((p) => p.kind === "update" && p.archived === true);
  if (what === "extras") return game.parts.filter((p) => p.kind === "extra" && p.archived === true);
  return [];
}

/** Where the part's entry lives (the engine keeps it there): the first archived part's storage, else the game's own. */
function storageOf(game: Game, parts: GamePart[]): StorageKind {
  const first = parts[0] ?? game.parts.find((p) => p.kind === "base");
  if (first) return first.storage;
  return game.storage === "console" ? "console" : "card";
}

/** Why nothing was found: say what is missing at the source (no folder, never looked through) before blaming the file. */
async function emptyReason(api: GamesApi): Promise<ReinstallReason> {
  const folders = await api.libraryFolders();
  const games = folders.folders.filter((f) => f.purpose === "games" && f.enabled);
  if (games.length === 0) return "no_folders";
  if (folders.packages === 0 || folders.lastScan === null) return "not_scanned";
  return "not_in_folders";
}

/**
 * Looks for the files of one archived part in the game library. Finds nothing without a say-so: a part whose library version is older than
 * the one the console lists is not offered (it would not bring the listed version back), and a damaged file is said to be damaged.
 */
export async function findReinstall(api: GamesApi, cardId: string, game: Game, what: ReinstallWhat): Promise<ReinstallFound | ReinstallBlocked> {
  const wanted = archivedParts(game, what);
  const consoleVersions = new Map(wanted.map((p) => [p.titleId.toLowerCase(), p.version]));
  const ask = (ids: string[]): LibrarySelectItem => ({ applicationId: game.id, titleIds: ids.length > 0 ? ids : undefined });
  const first = await api.librarySelect(cardId, [ask(wanted.map((p) => p.titleId))]);
  const mine = first.games.find((g) => g.applicationId === game.id);
  const refusal = first.refused.find((r) => r.applicationId === game.id);
  const held = (mine?.parts ?? []).filter((p) => what === "game" || consoleVersions.has(p.titleId.toLowerCase()));
  // The parts the folders hold at the console's listed version or newer.
  const usable = held.filter((p) => what === "game" || p.version >= (consoleVersions.get(p.titleId.toLowerCase()) ?? 0));
  if (usable.length === 0) {
    if (refusal?.code === "damaged") return { ok: false, reason: "damaged" };
    if (held.length > 0) {
      return { ok: false, reason: "older", libraryVersion: Math.max(...held.map((p) => p.version)), consoleVersion: Math.max(...held.map((p) => consoleVersions.get(p.titleId.toLowerCase()) ?? 0)) };
    }
    return { ok: false, reason: await emptyReason(api) };
  }
  let item = ask(wanted.map((p) => p.titleId));
  // Only the usable parts are planned: ask again so the engine remembers exactly those.
  if (what !== "game" && usable.length !== held.length) {
    item = ask(usable.map((p) => p.titleId));
    await api.librarySelect(cardId, [item]);
  }
  return { ok: true, foundIds: [selectionKey(item)], storage: storageOf(game, wanted), left: what === "game" ? 0 : Math.max(0, wanted.length - usable.length), count: usable.length };
}

export interface ManyFound {
  /** The keys `planAdd` takes, one per game whose files the folders hold (the engine remembers what each stands for). */
  foundIds: string[];
  /** Games the folders hold nothing usable for any more (a file went away, or it is damaged): they stay as they are. */
  left: Array<{ game: Game; code: "unknown_game" | "damaged" | "no_game" | "nothing_to_add" }>;
  /** The games the plan brings, with how many parts each has. */
  brought: Array<{ game: Game; parts: number; sizeBytes: number }>;
}

/**
 * Looks for the files of several archived GAMES at the moment the person starts the install: one call to `librarySelect` with every game (the engine's default
 * parts: the game, its newest update and every extra the folders hold), and the key of each game it can bring back. The caller groups by storage first.
 */
export async function findReinstallMany(api: GamesApi, cardId: string, games: readonly Game[]): Promise<ManyFound> {
  const items = games.map((game): LibrarySelectItem => ({ applicationId: game.id }));
  const picked = await api.librarySelect(cardId, items);
  const foundIds: string[] = [];
  const brought: ManyFound["brought"] = [];
  const left: ManyFound["left"] = [];
  for (const game of games) {
    const mine = picked.games.find((g) => g.applicationId === game.id);
    if (mine && mine.parts.length > 0) {
      foundIds.push(selectionKey({ applicationId: game.id }));
      brought.push({ game, parts: mine.parts.length, sizeBytes: mine.parts.reduce((sum, p) => sum + p.sizeBytes, 0) });
    } else {
      left.push({ game, code: picked.refused.find((r) => r.applicationId === game.id)?.code ?? "nothing_to_add" });
    }
  }
  return { foundIds, left, brought };
}
