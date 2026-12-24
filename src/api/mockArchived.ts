// ./src/api/mockArchived.ts
/**
 * The mock engine's archived games joined with the game folders: what the console remembers of each (its entry, an update, add-ons, where the entry lives) and, per game, one of
 * every case the review list has to say in words: everything is in the folders, only some add-ons, only an older update, a damaged file, a folder that cannot be reached, only an
 * update and no game, and nothing at all. The remembered parts go on the archived `Game`s (`rememberedParts`); the library's own files are `buildArchivedLibrary`, which answers
 * `libraryList` (when the review asks), `libraryGame` and `librarySelect` and nothing else, so the Game library screen's counts stay as they were.
 */
import type { MockGame, MockPart } from "./mockLibrary";
import type { Game, GamePart, LibraryFolder, StorageKind } from "./types";

const GB = 1_000_000_000;
const hex = (value: number, width: number) => value.toString(16).padStart(width, "0");

/** What the console remembers of the archived game at this position of the list: the release of its update, how many add-ons, where the entry lives. */
interface Remembered {
  update?: number;
  extras?: number;
  storage?: StorageKind;
}

const REMEMBERED: Remembered[] = [
  {}, // 0 Lantern Quest: the game only; no folder has it
  { update: 3, extras: 2 }, // 1 Skyway Racers 2: all of it is in the folders
  { update: 2, extras: 3 }, // 2 Garden Friends Deluxe: the folders have the game, its update and 1 of 3 add-ons
  { update: 3 }, // 3 Cafe Cuddles Party: the folders have only an older update (release 1)
  { update: 1, extras: 1, storage: "console" }, // 4 Dino Dig Junior: all of it is in the folders, the entry lives in the console storage
  { extras: 1 }, // 5 Pirate Cove Races: the game's file in the folders is damaged
  { update: 2 }, // 6 (no name): in a folder that cannot be reached
  {}, // 7 (no name): the folders only have an update, not the game
];

const prefixOf = (id: string) => id.slice(0, 12);
export const updateIdOf = (id: string) => `${prefixOf(id)}0800`;
export const extraIdOf = (id: string, number: number) => `${prefixOf(id)}1${hex(number, 3)}`;

/** The parts of the archived game at `index` as the console lists them (no files, so no size), and where its entry lives. */
export function rememberedParts(id: string, index: number): { parts: GamePart[]; storage: StorageKind } {
  const r = REMEMBERED[index] ?? {};
  const storage = r.storage ?? "card";
  const parts: GamePart[] = [{ titleId: id, kind: "base", version: 0, storage, sizeBytes: 0 }];
  if (r.update) parts.push({ titleId: updateIdOf(id), kind: "update", version: r.update * 65536, displayVersion: String(r.update), release: r.update, storage, sizeBytes: 0 });
  for (let k = 1; k <= (r.extras ?? 0); k += 1) parts.push({ titleId: extraIdOf(id, k), kind: "extra", version: 0, number: k, shortId: `…${extraIdOf(id, k).slice(-4)}`, storage, sizeBytes: 0 });
  return { parts, storage };
}

const SERVER = "Games on my server";
const OLD = "Old downloads";
const USB = "USB drive";

/** The files the game folders hold for the archived games, one case each (see REMEMBERED). They are answers of the library only: no card holds them. */
export function buildArchivedLibrary(archived: readonly Game[]): MockGame[] {
  const make = (index: number, folder: string, parts: { base?: number; update?: number; extras?: number; damaged?: boolean }): MockGame[] => {
    const game = archived[index];
    if (!game) return [];
    const part = (titleId: string, size: number): MockPart => ({ titleId, version: 0, sizeBytes: Math.round(size * GB) });
    const extras = Array.from({ length: parts.extras ?? 0 }, (_, k) => part(extraIdOf(game.id, k + 1), 0.3 + k * 0.2));
    return [
      {
        id: game.id,
        name: game.name,
        publisher: game.publisher,
        iconUrl: game.iconUrl,
        base: parts.base ? part(game.id, parts.base) : undefined,
        update: parts.update ? { titleId: updateIdOf(game.id), version: parts.update * 65536, sizeBytes: Math.round(0.4 * GB) } : undefined,
        extras,
        folders: [folder],
        damaged: parts.damaged === true,
        duplicate: false,
        needsNewerGame: false,
        mtime: 1_790_000_000,
        displayVersion: "1.0.0",
      },
    ];
  };
  return [
    ...make(1, SERVER, { base: 2.1, update: 3, extras: 2 }),
    ...make(2, OLD, { base: 3, update: 2, extras: 1 }),
    ...make(3, SERVER, { base: 1.4, update: 1 }),
    ...make(4, OLD, { base: 0.9, update: 1, extras: 1 }),
    ...make(5, SERVER, { base: 1, damaged: true }),
    ...make(6, USB, { base: 1.2, update: 2 }),
    ...make(7, SERVER, { update: 2 }),
  ];
}

/**
 * Which folders did not answer: the made-up library has one that never does (the USB drive), as before; a test names others (or none) to force "folder unreachable" and the
 * plain "not in your folders". A folder that is switched off or is not for games is left as it is.
 */
export function withOffline(folder: LibraryFolder, offline: ReadonlySet<string>, originalLabel: string, looked: boolean, lastScan: number): LibraryFolder {
  if (folder.purpose !== "games" || !folder.enabled) return folder;
  const down = offline.has(originalLabel);
  if (down && folder.reachable !== false) return { ...folder, reachable: false, state: "unreachable" };
  if (!down && folder.reachable === false) return { ...folder, reachable: true, state: looked ? "ready" : "not_scanned", lastScan: looked ? lastScan : null };
  return folder;
}
