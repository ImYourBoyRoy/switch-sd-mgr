// ./src/api/mockData.ts
/** Deterministic, realistic demo data for the mock engine: 40 games, cards, sources, health findings. */
import { t } from "../i18n";
import { shortId } from "./realMap";
import { rememberedParts } from "./mockArchived";
import type { CardGames, CardInfo, Game, GamePart, HealthReport, LibrarySource, StorageKind } from "./types";

const GB = 1_000_000_000;
const MB = 1_000_000;

/** Tiny seeded generator so tests and screenshots always see the same library. */
export function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const PALETTES: Array<[string, string]> = [
  ["#b8694c", "#d39a6e"],
  ["#4f78ad", "#86a9cf"],
  ["#7d6592", "#aa90bb"],
  ["#5a8a68", "#97b887"],
  ["#a96377", "#cf9a82"],
  ["#437f7d", "#7fb0a6"],
  ["#b87942", "#a9503f"],
  ["#5f7487", "#8fa475"],
];

/** A generated demo cover: a muted gradient and soft shapes, never letters (a game with no real picture gets the neutral tile, never initials). */
export function artwork(name: string, seed: number): string {
  const [a, b] = PALETTES[seed % PALETTES.length];
  void name;
  const svg =
    `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 256 256'>` +
    `<defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='${a}'/><stop offset='1' stop-color='${b}'/></linearGradient></defs>` +
    `<rect width='256' height='256' rx='36' fill='url(#g)'/>` +
    `<circle cx='${60 + (seed % 5) * 30}' cy='70' r='64' fill='white' fill-opacity='.14'/>` +
    `<circle cx='210' cy='${190 - (seed % 4) * 12}' r='80' fill='black' fill-opacity='.10'/>` +
    `</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const TITLES: Array<[string, string]> = [
  ["Pocket Quest Heroes", "Candy Peak Games"],
  ["Skyway Racers", "Turbo Fox"],
  ["Garden Friends", "Little Sprout Studio"],
  ["Cafe Cuddles", "Mochi Works"],
  ["Super Space Trucks", "Orbit Orange"],
  ["Dino Dig Deluxe", "Fossil Fun"],
  ["Ocean Explorers", "Blue Door"],
  ["Castle Builders", "Brick Bear"],
  ["Cooking Carnival", "Pepper & Pie"],
  ["Pixel Farm Days", "Tiny Barn"],
  ["Ninja Noodle Run", "Slurp Studio"],
  ["Magic Library", "Paper Lantern"],
  ["Kart Kingdom", "Turbo Fox"],
  ["Robot Rescue Squad", "Gearhead"],
  ["Pony Valley", "Meadow Games"],
  ["Mini Golf Galaxy", "Orbit Orange"],
  ["Bubble Pop Party", "Candy Peak Games"],
  ["Lost Island Mystery", "Blue Door"],
  ["Wizard Academy", "Paper Lantern"],
  ["Soccer Stars Junior", "Goalpost Co"],
  ["Train Town", "Brick Bear"],
  ["Painter's Playground", "Little Sprout Studio"],
  ["Bug Safari", "Fossil Fun"],
  ["Pirate Cove Party", "Slurp Studio"],
  ["Snow Day Adventure", "Meadow Games"],
  ["Rocket Rabbit", "Gearhead"],
  ["Block Party Builder", "Brick Bear"],
  ["Fishing Friends", "Blue Door"],
  ["Dance Disco Deluxe", "Mochi Works"],
  ["Tiny Town Tycoon", "Tiny Barn"],
  ["Monster Match", "Candy Peak Games"],
  ["Jungle Jump", "Fossil Fun"],
  ["Cloud Kingdom", "Paper Lantern"],
  ["Skate Park Heroes", "Turbo Fox"],
  ["Bakery Rush", "Pepper & Pie"],
  ["Puppy Playhouse", "Meadow Games"],
  ["Space Cadets", "Orbit Orange"],
  ["Mystery Mansion", "Gearhead"],
  ["Bike Trail Blast", "Goalpost Co"],
  ["Story Seeds", "Little Sprout Studio"],
];

export const MOCK_NOW = 1_795_700_000;

function part(titleId: string, kind: GamePart["kind"], version: number, display: string, storage: StorageKind, size: number, name?: string): GamePart {
  return { titleId, kind, version, displayVersion: display, storage, sizeBytes: size, name, ...(name ? { nameSource: "card" as const } : {}), ...(kind === "update" ? { release: Math.floor(version / 65536) } : {}) };
}

/** An extra as the engine describes it: a number, the end of its id, a release and, when one is known, a name and where it came from. */
function extra(appId: string, number: number, storage: StorageKind, size: number, name?: string, nameSource?: GamePart["nameSource"], archived = false): GamePart {
  const titleId = `${appId.slice(0, 12)}${((Number.parseInt(appId.slice(12, 13), 16) + 1) % 16).toString(16)}${number.toString(16).padStart(3, "0")}`;
  return { titleId, kind: "extra", version: 65536, displayVersion: undefined, storage, sizeBytes: archived ? 0 : size, number, shortId: `…${titleId.slice(-4)}`, release: 1, ...(name ? { name, nameSource } : {}), ...(archived ? { archived: true } : {}) };
}

export function buildGames(): Game[] {
  const rnd = seeded(20261127);
  return TITLES.map(([name, publisher], index) => {
    const id = `0100${(0x1a2b3c4d + index * 0x1111).toString(16).padStart(8, "0")}${(index * 7 % 16).toString(16)}000`.slice(0, 16);
    const storage: StorageKind = index % 3 === 0 ? "console" : "card";
    const base = Math.round((0.15 + rnd() * 5.5) * GB);
    const hasUpdate = rnd() > 0.35;
    const updateSize = hasUpdate ? Math.round((0.03 + rnd() * 0.9) * GB) : 0;
    const extras = rnd() > 0.55 ? 1 + Math.floor(rnd() * 4) : 0;
    const parts: GamePart[] = [part(id, "base", 0, "1.0.0", storage, base)];
    if (hasUpdate) parts.push(part(id.slice(0, 13) + "800", "update", 65536 * (1 + Math.floor(rnd() * 3)), `1.${1 + Math.floor(rnd() * 3)}.0`, storage, updateSize));
    for (let e = 0; e < extras; e += 1) {
      parts.push(extra(id, e + 1, storage, Math.round((0.002 + rnd() * 0.3) * GB)));
    }
    const size = parts.reduce((sum, p) => sum + p.sizeBytes, 0);
    const game: Game = {
      id,
      name,
      publisher,
      displayVersion: hasUpdate ? (parts[1].displayVersion ?? "1.0.0") : "1.0.0",
      iconUrl: index % 7 === 3 ? undefined : artwork(name, index), // a few games have no picture yet, to show the neutral tile
      sizeBytes: size,
      storage,
      parts,
      extraMissing: rnd() > 0.8 ? 1 + Math.floor(rnd() * 3) : 0,
      problems: [],
      lastPlayed: rnd() > 0.3 ? MOCK_NOW - Math.floor(rnd() * 400) * 86400 : undefined,
    };
    if (rnd() > 0.75) game.update = { toVersion: `1.${4 + Math.floor(rnd() * 3)}.0`, sizeBytes: Math.round((0.05 + rnd() * 0.6) * GB), sourceLabel: "Games on my server" };
    return game;
  }).map((game, index) => {
    // A few honest problems so the UI has something to show.
    if (index === 6) return { ...game, problems: [{ code: "content_missing" as const }] };
    if (index === 17) return { ...game, problems: [{ code: "needs_newer_system" as const }] };
    if (index === 29) return { ...game, problems: [{ code: "ticket_missing" as const }] };
    return game;
  });
}

/**
 * Archived games, as the console keeps them: an entry with no files. The first ones have a name (the console cached it),
 * the last two do not, so the plain stand-in built from the id shows.
 */
const ARCHIVED_TITLES: Array<[string | null, string]> = [
  ["Lantern Quest", "Paper Lantern"],
  ["Skyway Racers 2", "Turbo Fox"],
  ["Garden Friends Deluxe", "Little Sprout Studio"],
  ["Cafe Cuddles Party", "Mochi Works"],
  ["Dino Dig Junior", "Fossil Fun"],
  ["Pirate Cove Races", "Slurp Studio"],
  [null, ""],
  [null, ""],
];

export function buildArchivedGames(count = ARCHIVED_TITLES.length): Game[] {
  return ARCHIVED_TITLES.slice(0, count).map(([name, publisher], index) => {
    const id = `0100${(0x5a6b7c8d + index * 0x2222).toString(16).padStart(8, "0")}${(index * 3 % 16).toString(16)}000`.slice(0, 16);
    // What the console remembers: the game, and for most an update and add-ons; one entry lives in the console's own storage (mockArchived.ts).
    const remembered = rememberedParts(id, index);
    return {
      id,
      name: name ?? t("games.archived.name", { id: shortId(id) }),
      publisher,
      displayVersion: name ? "1.0.0" : "",
      iconUrl: name ? artwork(name, index + 3) : undefined, // the console's cache keeps the picture of a named game
      sizeBytes: 0,
      storage: remembered.storage,
      parts: remembered.parts,
      extraMissing: 0,
      problems: [],
      archived: true,
    };
  });
}

/** A game that runs but whose update is archived (the shape of No Man's Sky on the test card): the base is real, the update has no files. */
export function buildPartlyArchivedGame(): Game {
  const id = "0100853015e86000";
  return {
    id,
    name: "Starfall Drifter",
    publisher: "Orbit Orange",
    displayVersion: "6.45.0",
    iconUrl: artwork("Starfall Drifter", 5),
    sizeBytes: 3 * GB,
    storage: "console",
    parts: [part(id, "base", 0, "1.0.0", "console", 3 * GB), { ...part(id.slice(0, 13) + "800", "update", 65536 * 77, "77", "card", 0), archived: true }],
    extraMissing: 0,
    problems: [],
  };
}

/**
 * The same game with an archived update: it runs, the console keeps the update's entry, its files are gone. Used for a game that none of the made-up
 * game folders has a file for, so "Install the update again" shows the three-part "not in your folders" answer.
 */
export function withArchivedUpdate(game: Game): Game {
  const update: GamePart = { ...part(game.id.slice(0, 13) + "800", "update", 65536 * 9, "9", "card", 0), archived: true };
  const [base, ...rest] = game.parts.filter((p) => p.kind !== "update");
  const parts = [base, update, ...rest];
  return { ...game, parts, update: undefined, sizeBytes: parts.reduce((sum, p) => sum + p.sizeBytes, 0) };
}

/**
 * A game with six extras, as a real card shows them: some named (from the online title list or from a library file name), some
 * only a stand-in because nothing knows their names, one archived (its files are gone, the console keeps the entry), one on the
 * console's own storage while the rest are on the memory card.
 */
export function buildGameWithExtras(): Game {
  const id = "0100aa00bbcc4000";
  const base = part(id, "base", 0, "1.0.0", "card", 4.2 * GB);
  const update = part(id.slice(0, 13) + "800", "update", 65536 * 3, "3", "card", 0.6 * GB);
  const extras = [
    extra(id, 1, "card", 1.1 * GB, "Mountain Tracks Pack", "online"),
    extra(id, 2, "card", 0.9 * GB, "Beach Cup", "online"),
    extra(id, 3, "card", 0.35 * GB),
    extra(id, 4, "console", 0.2 * GB, "Golden Kart", "library"),
    extra(id, 5, "card", 0, undefined, undefined, true),
    extra(id, 6, "card", 0.5 * GB, "Night Cup", "online"),
  ];
  const parts = [base, update, ...extras];
  return {
    id,
    name: "Kart Kingdom Deluxe",
    publisher: "Turbo Fox",
    displayVersion: "1.3.0",
    iconUrl: artwork("Kart Kingdom Deluxe", 2),
    sizeBytes: parts.reduce((sum, p) => sum + p.sizeBytes, 0),
    storage: "both",
    parts,
    extraMissing: 0,
    problems: [],
    lastPlayed: MOCK_NOW - 3 * 86400,
  };
}

/** A game with 99 extras (one real card has that many): names for about half of them, three archived. */
export function buildGameWith99Extras(): Game {
  const id = "0100dd00eeff6000";
  const base = part(id, "base", 0, "1.0.0", "card", 9.8 * GB);
  const update = part(id.slice(0, 13) + "800", "update", 65536 * 12, "12", "card", 1.4 * GB);
  const extras = Array.from({ length: 99 }, (_, i) => {
    const number = i + 1;
    const archived = number % 25 === 0;
    const size = Math.round((0.01 + ((number * 37) % 23) / 100) * GB);
    if (number % 2 === 1) return extra(id, number, "card", size, number % 3 === 0 ? `Costume Set ${Math.ceil(number / 2)}` : `Story Chapter ${Math.ceil(number / 2)}`, number % 9 === 0 ? "library" : "online", archived);
    return extra(id, number, "card", size, undefined, undefined, archived);
  });
  const parts = [base, update, ...extras];
  return {
    id,
    name: "Legend of the Long Road",
    publisher: "Paper Lantern",
    displayVersion: "2.0.1",
    iconUrl: artwork("Legend of the Long Road", 4),
    sizeBytes: parts.reduce((sum, p) => sum + p.sizeBytes, 0),
    storage: "card",
    parts,
    extraMissing: 0,
    problems: [],
    lastPlayed: MOCK_NOW - 9 * 86400,
  };
}

/**
 * A card shaped like the owner's real SWITCH2: a console that keeps its games in its OWN storage (SysNAND), installed by the console into the card's
 * Nintendo folder, and a stale emuMMC that keeps no games here. The games are read from the card's files alone, so every row has real sizes and no row is
 * "0 B"; two have no name (the card has them, nothing could read the name) and one has a main part that needs a newer key file. All names are made up.
 */
export function buildSysnandGames(): Game[] {
  const rows: Array<[string, string, number, number, number, number, "known" | "unnamed" | "baseless"]> = [
    ["Harbor Lights", "Blue Door", 7.2, 0.4, 2, 0, "known"],
    ["Kart Kingdom Deluxe", "Turbo Fox", 12.1, 0.6, 0, 3, "known"],
    ["Starfall Drifter", "Orbit Orange", 5.3, 0.1, 0, 0, "known"],
    ["Pocket Quest Heroes", "Candy Peak Games", 16.9, 2.1, 0, 4, "known"],
    ["Meadow Match", "Meadow Games", 3.1, 0, 0, 0, "known"],
    ["Legend of the Long Road", "Paper Lantern", 18.6, 1.4, 0, 101, "known"],
    ["Fossil Flyers", "Fossil Fun", 8.3, 0.3, 0, 1, "known"],
    ["Garden Friends", "Meadow Games", 2.9, 0.1, 0, 0, "known"],
    ["Volcano Run", "Fossil Fun", 6.9, 0.2, 0, 0, "known"],
    ["Treasure Tides", "Blue Door", 5.7, 0, 0, 0, "known"],
    ["Pet Parade", "Meadow Games", 28.9, 1.8, 0, 8, "known"],
    ["Hero Hall", "Candy Peak Games", 3.8, 0, 0, 0, "known"],
    ["Cloud Courier", "Orbit Orange", 5.9, 0.1, 0, 0, "known"],
    ["Bug Safari", "Turbo Fox", 17.5, 0.9, 0, 2, "known"],
    ["Paper Pirates", "Paper Lantern", 7.7, 0.2, 0, 0, "known"],
    ["Moon Market", "Blue Door", 8.3, 0, 0, 0, "unnamed"],
    ["Snow Sprint", "", 6.0, 0, 0, 0, "unnamed"],
    ["Zephyr Zone", "Orbit Orange", 0, 0.05, 0, 1, "baseless"],
  ];
  return rows.map(([name, publisher, base, update, , extras, state], index) => {
    const id = `0100${(0x4c11 + index * 0x2d3).toString(16).padStart(4, "0")}${(0x80 + index).toString(16).padStart(2, "0")}${(index * 5 % 16).toString(16)}0${index.toString(16).padStart(2, "0")}000`.slice(0, 16);
    const parts: GamePart[] = [];
    if (state !== "baseless") parts.push(part(id, "base", 0, "1.0.0", "card", Math.round(base * GB)));
    if (update > 0) parts.push(part(id.slice(0, 13) + "800", "update", 65536 * (1 + (index % 4)), String(1 + (index % 4)), "card", Math.round(update * GB)));
    for (let e = 0; e < Math.min(extras, 6); e += 1) parts.push(extra(id, e + 1, "card", Math.round(0.02 * GB)));
    const sizeBytes = parts.reduce((sum, p) => sum + p.sizeBytes, 0);
    const unnamed = state === "unnamed";
    const game: Game = {
      id,
      name: unnamed ? t("games.nameUnknown", { id: shortId(id) }) : name,
      publisher,
      displayVersion: unnamed ? "" : "1.0.0",
      iconUrl: unnamed ? undefined : artwork(name, index),
      ...(unnamed ? {} : { iconSource: "card" as const, nameSource: "card" as const }),
      sizeBytes,
      storage: "card",
      parts,
      extraMissing: 0,
      problems: state === "baseless" ? [{ code: "base_unreadable" as const }] : [],
      lastPlayed: undefined,
      ...(state === "baseless" ? { baseReason: "1 part of the games on this card is made for a newer key than the card's key file has (key_area_key_application_13). Nothing on the card was changed, and every game's other parts are listed. Dump the keys again with Lockpick_RCM on the console (after its latest update) and put the new prod.keys in the switch folder of the card." } : {}),
    };
    if (unnamed) {
      game.nameKnown = false;
      game.nameReason = "The name is stored in a part of the game that needs a newer key file than this card has. The Game names database can name it by its game number.";
    }
    return game;
  });
}

/** The games that card's emuMMC keeps in its own storage (read only): six games and an installer, as on the real card. */
export function buildSysnandEmummcGames(): Game[] {
  const rows: Array<[string, string, string, number]> = [
    ["Lantern Lake", "Paper Lantern", "1.2.0", 6.4],
    ["Brick Bear Builders", "Brick Bear", "1.0.3", 3.9],
    ["Meadow Match", "Meadow Games", "1.0.0", 0.6],
    ["Mochi Cafe Days", "Mochi Works", "2.1.0", 4.7],
    ["Orbit Orange Rally", "Orbit Orange", "1.4.1", 5.2],
    ["Gearhead Garage", "Gearhead", "1.1.0", 2.8],
    ["Package Shelf", "Homebrew", "17.0", 0.05],
  ];
  return rows.map(([name, publisher, version, size], index) => {
    const id = `0100e${index.toString(16)}00${(0x3a1 + index * 0x1f).toString(16).padStart(3, "0")}${index.toString(16)}0000`.slice(0, 16);
    const bytes = Math.round(size * GB);
    return { id, name, publisher, displayVersion: version, iconUrl: artwork(name, index + 2), iconSource: "card" as const, nameSource: "card" as const, sizeBytes: bytes, storage: "console" as const, parts: [part(id, "base", 0, version, "console", bytes)], extraMissing: 0, problems: [] };
  });
}

export function buildSysnandCard(): CardInfo {
  return { id: "card-switch2", label: "SWITCH2", role: "memory_card", sizeBytes: 253.4 * GB, freeBytes: 42.4 * GB, health: "ok", writable: true };
}

/** What the card's games capability says for a card that keeps its games in the console's own storage (the engine's words, in the screens' shape). */
export function buildSysnandCapability(): CardGames {
  return {
    home: "sysnand",
    canList: true,
    canChange: false,
    canInstall: true,
    emummcUsable: true,
    why: { whatHappened: "These games live in your console's own storage.", stillSafe: "This app can show them but cannot change them, and nothing on the card was touched.", whatToDo: "Use the console's Manage Software to remove or update them. You can still add games to the emuMMC on this card." },
    sysnandFiles: 394,
    sysnandBytes: 177_623_769_088,
    keysSource: "card_file",
    consoleFingerprint: "4D2B-A07E-91C3-5BF2",
  };
}

/** The health of that card, as the engine words it: what passed, what is worth a look, and what could not be checked (never a problem). */
export function buildSysnandHealth(): HealthReport {
  return {
    overall: "good",
    headline: "Everything the app could check is fine.",
    notChecked: [],
    findings: [
      { id: "s1", code: "games_complete", severity: "ok", title: "Every game has its files", whatHappened: "All 18 game(s) the app could read have every part their own list names.", stillSafe: "Nothing was changed.", whatToDo: "Nothing to do." },
      { id: "s2", code: "files_open", severity: "ok", title: "Every game file opens", whatHappened: "All 394 game files on the card could be opened with this card's keys.", stillSafe: "Nothing was changed.", whatToDo: "Nothing to do." },
      { id: "s3", code: "enough_space", severity: "ok", title: "There is room left", whatHappened: "39.5 GB of the memory card is free (16%).", stillSafe: "Nothing was changed.", whatToDo: "Nothing to do." },
      { id: "s4", code: "emummc_unused", severity: "info", title: "The emuMMC has no game folder on this card", whatHappened: "This card has an emuMMC, but the folder it would keep games in on the card is not there, so none of the games on the card belong to it. They belong to the console's own storage.", stillSafe: "Nothing was changed, and both the emuMMC and the games are as they were.", whatToDo: "Nothing to do if you only use the console's own storage." },
    ],
    unchecked: [
      { id: "u1", code: "games_need_newer_keys", title: "Games whose list needs a newer key file", whatHappened: "1 game list(s) on the card need a newer key file than this card has, so those games could not be named or checked.", stillSafe: "Nothing was changed, and nothing is known to be wrong.", whatToDo: "Dump the keys again with Lockpick_RCM on the console (after its latest update) and put the new prod.keys in the switch folder of the card." },
      { id: "u2", code: "console_list", title: "Whether the console still lists each game", whatHappened: "The console keeps its list of installed games in its own storage, which this app cannot read from the card, so the files were not compared with that list.", stillSafe: "Nothing was changed, and nothing is known to be wrong.", whatToDo: "Nothing to do. The console's Manage Software shows that list." },
    ],
  };
}

export function buildCards(): CardInfo[] {
  return [
    { id: "card-test", label: "SWITCHTEST", role: "test_card", sizeBytes: 62.5 * GB, freeBytes: 41.2 * GB, health: "ok", writable: true, firmware: "23.5.0" },
    { id: "card-main", label: "SWITCH SD", role: "memory_card", sizeBytes: 512.7 * GB, freeBytes: 33 * GB, health: "attention", writable: false, reason: "main", firmware: "23.5.0" },
    { id: "card-rcm", label: "RCMLoader One", role: "rcm_loader", sizeBytes: 2 * MB, freeBytes: 1.5 * MB, health: "ok", writable: false, reason: "rcm" },
  ];
}

export function buildSources(): LibrarySource[] {
  return [
    { id: "s1", label: "Games on my server", path: "/mnt/server/Games/Switch", priority: 1, enabled: true, files: 412, reachable: true },
    { id: "s2", label: "Old downloads", path: "/mnt/server/Games/Switch_Moved", priority: 2, enabled: true, files: 118, reachable: true },
    { id: "s3", label: "USB drive", path: "/media/usb/switch", priority: 3, enabled: false, files: 0, reachable: false },
  ];
}

export function buildHealth(): HealthReport {
  return {
    overall: "attention",
    headline: "A few things to look at",
    notChecked: [],
    // One set of tidy-up numbers for every screen: 6 empty folders found (4 on the console storage, which the clean-up removes; 2 on the memory card, which it leaves).
    tidy: { emptyFoldersFound: 6, emptyFoldersRemovable: 4, emptyFoldersRemovableOnCard: 2, archiveMarkers: 2 },
    findings: [
      { id: "f1", code: "files_verified", severity: "ok", title: "Your files are all in the right places", whatHappened: "We read the files of every game and they all look right.", stillSafe: "Your games were not changed.", whatToDo: "Nothing to do." },
      { id: "f2", code: "empty_folders", severity: "advice", count: 4, fixCount: 4, fixId: "fix-folders", fixKind: "console_tidy", safeFix: true, title: "Empty folders on the console storage", whatHappened: "4 empty folders are left over from removed games.", stillSafe: "They are harmless; the console leaves some behind itself.", whatToDo: "You can tidy them up (a safe clean-up).", details: ["Contents/registered/ab12", "Contents/registered/cd34"] },
      { id: "f2b", code: "empty_folders", severity: "advice", count: 2, fixCount: 2, fixKind: "card_tidy", title: "Empty folders on the memory card", whatHappened: "2 empty folders are left over from removed games.", stillSafe: "They are harmless; the console leaves some behind itself.", whatToDo: "You can tidy them up (a safe clean-up).", details: ["Contents/registered/ef56", "Contents/registered/gh78"] },
      { id: "f3", code: "leftover_files", severity: "warning", count: 3, fixId: "fix-unused", safeFix: true, bytes: 900_000_000, title: "Some files are not used by any game", whatHappened: "3 files take up 900 MB and no game needs them.", stillSafe: "Your games were not changed.", whatToDo: "Tidy them away to get the space back." },
      { id: "f4", code: "broken_games", severity: "problem", count: 1, title: "One game is broken", whatHappened: "One game has its entry but some of its files are missing.", stillSafe: "Your other games are fine.", whatToDo: "Removing the game and adding it again usually does it." },
    ],
  };
}
