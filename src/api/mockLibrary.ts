// ./src/api/mockLibrary.ts
/**
 * A made-up game library for the mock engine: 500+ games with updates, extras, two folders, a damaged game, a duplicate, and a card that holds
 * some of it, so `?mock=1` shows the Game library screen and the Add games step the way the real engine fills them (streaming included).
 * It answers `libraryList`, `libraryGame` and `librarySelect` the way core/gamelibrary.rs does (same tags, counts, groups and card comparison),
 * in a few dozen lines. All names are made up. Deterministic: the same count always gives the same library.
 */
import { t } from "../i18n";
import { artwork, seeded } from "./mockData";
import type {
  LibraryCardState,
  LibraryCounts,
  LibraryFile,
  LibraryFilterId,
  LibraryFolder,
  LibraryGame,
  LibraryGameDetail,
  LibraryList,
  LibraryPart,
  LibraryQuery,
  LibrarySelectItem,
  LibrarySelection,
  LibraryTag,
} from "./types";

const GB = 1_000_000_000;
const MB = 1_000_000;

const FIRST = ["Pocket", "Skyway", "Garden", "Cafe", "Space", "Dino", "Ocean", "Treasure", "Pet", "Hero", "Volcano", "Bug", "Pixel", "Moon", "Echo", "Turbo", "Castle", "Rocket", "Candy", "Forest", "Crystal", "Thunder", "Mango", "Cosmic", "Velvet", "Jolly", "Lucky", "Marble", "Neon", "Paper", "Quiet", "River", "Sunny", "Tiny", "Wild", "Zesty", "Amber", "Brave", "Clever", "Dusty"];
const SECOND = ["Quest", "Racers", "Friends", "Cuddles", "Trucks", "Dig", "Explorers", "Tides", "Parade", "Hall", "Run", "Safari", "Pirates", "Bakery", "Valley", "Tadpoles", "Cats", "Radio", "Kingdom", "Island", "Rangers", "Workshop", "Garden", "Heroes", "Party", "Tales", "Town", "Rally", "Blocks", "Legends"];
const MAKERS = ["Candy Peak Games", "Turbo Fox", "Little Sprout Studio", "Mochi Works", "Orbit Orange", "Fossil Fun", "Blue Door", "Meadow Games", "Pixel Harbor", "Lantern Lane", "Moss & Stone", "Quiet Owl Games"];
const FOLDERS = ["Games on my server", "Old downloads"];
/** The few extras that have a name from a package's file name (the rest show their number, as the engine does). */
const EXTRA_NAMES = ["Expansion Pass", "Costume Pack", "Bonus Levels", "Soundtrack", "Starter Bundle"];

export interface MockPart {
  titleId: string;
  version: number;
  sizeBytes: number;
  name?: string;
}

export interface MockGame {
  id: string;
  name: string;
  publisher: string;
  iconUrl?: string;
  base?: MockPart;
  update?: MockPart;
  extras: MockPart[];
  folders: string[];
  damaged: boolean;
  duplicate: boolean;
  /** An extra that needs a newer game than the library holds. */
  needsNewerGame: boolean;
  mtime: number;
  displayVersion: string;
}

const hex = (value: number, width: number) => value.toString(16).padStart(width, "0");

export function buildMockLibrary(count: number): MockGame[] {
  const random = seeded(4242);
  const games: MockGame[] = [];
  const used = new Set<string>();
  for (let i = 0; i < count; i += 1) {
    let name = `${FIRST[Math.floor(random() * FIRST.length)]} ${SECOND[Math.floor(random() * SECOND.length)]}`;
    if (used.has(name)) name = `${name} ${Math.floor(random() * 9) + 2}`;
    if (used.has(name)) name = `${name} ${i}`;
    used.add(name);
    const id = `0100${hex(0x1000 + i * 3, 8)}0000`;
    const prefix = id.slice(0, 12);
    const hasUpdate = random() < 0.42;
    const extrasCount = random() < 0.35 ? Math.floor(random() * 6) + 1 : 0;
    const folder = random() < 0.7 ? FOLDERS[0] : FOLDERS[1];
    const extras: MockPart[] = Array.from({ length: extrasCount }, (_, k) => ({ titleId: `${prefix}1${hex(k + 1, 3)}`, version: 0, sizeBytes: Math.round((0.05 + random() * 0.45) * GB), name: random() < 0.25 ? EXTRA_NAMES[k % EXTRA_NAMES.length] : undefined }));
    const base: MockPart = { titleId: id, version: 0, sizeBytes: Math.round((0.2 + random() * 3) * GB) };
    const release = 1 + Math.floor(random() * 6);
    games.push({
      id,
      name,
      publisher: MAKERS[Math.floor(random() * MAKERS.length)],
      // Most games have the package's own picture; the rest show the neutral tile, as the real data will.
      iconUrl: random() < 0.72 ? artwork(name, i) : undefined,
      base,
      update: hasUpdate ? { titleId: `${prefix}0800`, version: release * 65536, sizeBytes: Math.round((0.05 + random() * 0.8) * GB) } : undefined,
      extras,
      folders: [folder],
      damaged: false,
      duplicate: false,
      needsNewerGame: false,
      mtime: 1_790_000_000 - Math.floor(random() * 30_000_000),
      displayVersion: `1.${Math.floor(random() * 5)}.${Math.floor(random() * 10)}`,
    });
  }
  // A few special cases, away from the games the card holds (the card takes the first third, up to 12) so each shows without looking for it.
  const cardSize = Math.min(12, Math.floor(count / 3));
  const at = (i: number) => games[Math.min(count - 1, i)];
  if (count > 6) {
    at(cardSize + 1).damaged = true;
    at(cardSize).duplicate = true;
    at(cardSize).folders = [FOLDERS[0], FOLDERS[1]];
    const needy = at(cardSize + 2);
    needy.needsNewerGame = true;
    needy.update = needy.update ?? { titleId: `${needy.id.slice(0, 12)}0800`, version: 65536, sizeBytes: 300 * MB };
    needy.extras = needy.extras.length ? needy.extras : [{ titleId: `${needy.id.slice(0, 12)}1001`, version: 0, sizeBytes: 400 * MB }];
    // An update and extras whose game is nowhere in the folders.
    const orphan = at(cardSize + 3);
    orphan.base = undefined;
    orphan.update = orphan.update ?? { titleId: `${orphan.id.slice(0, 12)}0800`, version: 131072, sizeBytes: 500 * MB };
  }
  return games;
}

/**
 * Files the library holds for archived parts of games on the test card (the console keeps their entries, the files are gone): the update of
 * Starfall Drifter and the fifth extra of Kart Kingdom Deluxe. They answer `libraryGame` and `librarySelect` only, so the folder counts and the
 * list of the Game library stay as they were. Every other archived part has no file here, which is how "Install again" shows its "not in your folders" answer.
 */
export function buildReinstallLibrary(): MockGame[] {
  const fileOf = (id: string, name: string, publisher: string, part: Partial<Pick<MockGame, "update" | "extras">>): MockGame => ({ id, name, publisher, ...part, extras: part.extras ?? [], folders: [FOLDERS[0]], damaged: false, duplicate: false, needsNewerGame: false, mtime: 1_790_000_000, displayVersion: "1.0.0" });
  return [
    fileOf("0100853015e86000", "Starfall Drifter", "Orbit Orange", { update: { titleId: "0100853015e86800", version: 65536 * 77, sizeBytes: Math.round(1.2 * GB) } }),
    fileOf("0100aa00bbcc4000", "Kart Kingdom Deluxe", "Turbo Fox", { extras: [{ titleId: "0100aa00bbcc5005", version: 65536, sizeBytes: Math.round(0.4 * GB) }] }),
  ];
}

export interface MockCardGame {
  base?: number;
  patch?: number;
  addons: Set<string>;
}

/** What the test card holds: the first games, a few with an older update or missing extras. */
export function buildMockCard(games: readonly MockGame[]): Map<string, MockCardGame> {
  const card = new Map<string, MockCardGame>();
  const held = games.slice(0, Math.min(12, Math.floor(games.length / 3)));
  // The first game on the card that has extras always lacks the last one, so "extra content ready" shows for a game that is really there.
  const firstWithExtras = held.findIndex((g) => g.base && g.extras.length > 0);
  held.forEach((g, i) => {
    if (!g.base) return;
    card.set(g.id, {
      base: 0,
      // Every third game on the card has an older update than the library, so "Update ready" shows.
      patch: g.update ? (i % 3 === 0 ? Math.max(0, g.update.version - 65536) : g.update.version) : undefined,
      // Every fourth has all but the last extra.
      addons: new Set(g.extras.slice(0, i % 4 === 0 || i === firstWithExtras ? Math.max(0, g.extras.length - 1) : g.extras.length).map((e) => e.titleId)),
    });
  });
  return card;
}

export function folderCounts(games: readonly MockGame[], label: string) {
  let files = 0;
  let gamesCount = 0;
  let updates = 0;
  let extras = 0;
  let damaged = 0;
  for (const g of games) {
    if (!g.folders.includes(label)) continue;
    if (g.base) {
      files += 1;
      gamesCount += 1;
    }
    if (g.update) {
      files += 1;
      updates += 1;
    }
    files += g.extras.length;
    extras += g.extras.length;
    if (g.damaged) damaged += 1;
  }
  return { files, games: gamesCount, updates, extras, damaged };
}

export function mockFolders(games: readonly MockGame[], scanned: boolean, lastScan: number | null): LibraryFolder[] {
  const make = (label: string, path: string, priority: number, purpose: LibraryFolder["purpose"], enabled: boolean, reachable: boolean | null): LibraryFolder => ({
    id: label,
    label,
    path,
    purpose,
    enabled,
    priority,
    state: purpose !== "games" ? "not_scanned_here" : !enabled ? "paused" : reachable === false ? "unreachable" : scanned ? "ready" : "not_scanned",
    reachable,
    lastScan: scanned && purpose === "games" && reachable !== false ? lastScan : null,
    counts: purpose === "games" && scanned ? folderCounts(games, label) : { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 },
  });
  return [make(FOLDERS[0], "/mnt/server/Games/Switch", 1, "games", true, true), make(FOLDERS[1], "/mnt/server/Games/Switch_Moved", 2, "games", true, true), make("USB drive", "/media/usb/switch", 3, "games", true, false), make("Firmware downloads", "/mnt/server/Firmware", 4, "firmware", true, null)];
}

// ---- the list ------------------------------------------------------------------------------------------------------------------------------

const ALL_IDS: Array<LibraryFilterId | "all"> = ["all", "complete", "missing_update", "missing_extras", "damaged", "duplicate", "no_base", "on_card", "not_on_card", "new_to_card", "update_ready", "extras_ready", "ready", "cant_add"];

const releaseOf = (v: number) => (v % 65536 === 0 && v > 0 ? v >> 16 : undefined);

function cardState(game: MockGame, held: MockCardGame | undefined): LibraryCardState {
  const onCard = held !== undefined;
  const baseOnCard = held?.base !== undefined;
  const newToCard = !baseOnCard && game.base !== undefined && !game.damaged;
  const updateReady = baseOnCard && game.update !== undefined && !game.damaged && game.update.version > (held?.patch ?? 0);
  const extrasToAdd = game.extras.filter((e) => !held?.addons.has(e.titleId)).length;
  const cantAdd: LibraryCardState["cantAdd"] = !baseOnCard && !game.base ? "no_game" : !baseOnCard && game.damaged ? "damaged" : undefined;
  const addTitleIds = defaultParts(game, held).map((p) => p.titleId);
  const addBytes = defaultParts(game, held).reduce((sum, p) => sum + p.sizeBytes, 0);
  return { onCard, baseVersion: held?.base, updateVersion: held?.patch, extras: held?.addons.size ?? 0, newToCard, updateReady, extrasToAdd, libraryMissingUpdate: (held?.patch ?? 0) > (game.update?.version ?? 0), extrasOnlyOnCard: 0, cantAdd, addTitleIds, addBytes };
}

/** The parts "Add" brings by default: the game when the card lacks it, a newer update, and the extras the card lacks. */
export function defaultParts(game: MockGame, held: MockCardGame | undefined): MockPart[] {
  if (game.damaged) return [];
  const baseOnCard = held?.base !== undefined;
  if (!baseOnCard && !game.base) return [];
  const out: MockPart[] = [];
  if (!baseOnCard && game.base) out.push(game.base);
  if (game.update && game.update.version > (held?.patch ?? 0)) out.push(game.update);
  for (const extra of game.extras) if (!held?.addons.has(extra.titleId)) out.push(extra);
  return out;
}

function tagsOf(game: MockGame, card: LibraryCardState | undefined): LibraryTag[] {
  const tags: LibraryTag[] = [];
  if (game.damaged) tags.push("damaged");
  if (!game.base) tags.push("no_base");
  const missingUpdate = game.needsNewerGame || card?.libraryMissingUpdate === true;
  if (missingUpdate) tags.push("missing_update");
  if (game.duplicate) tags.push("duplicate");
  if (card) {
    if (card.newToCard) tags.push("new_to_card");
    if (card.updateReady) tags.push("update_ready");
    if (card.extrasToAdd > 0 && card.onCard && !card.newToCard) tags.push("extras_ready");
    tags.push(card.onCard ? "on_card" : "not_on_card");
    if (card.cantAdd) tags.push("cant_add");
  }
  if (!(game.damaged || !game.base || missingUpdate)) tags.push("complete");
  return tags;
}

const letterOf = (name: string) => {
  const c = name.match(/[A-Za-z0-9]/)?.[0] ?? "#";
  return /[A-Za-z]/.test(c) ? c.toUpperCase() : "#";
};

function statusOf(tags: readonly LibraryTag[]): string {
  if (tags.some((x) => x === "damaged" || x === "no_base" || x === "missing_update" || x === "missing_extras")) return "needs_attention";
  if (tags.some((x) => x === "new_to_card" || x === "update_ready" || x === "extras_ready")) return "ready";
  return "complete";
}

function rowOf(game: MockGame, held: MockCardGame | undefined, withCard: boolean, group: LibraryQuery["group"]): LibraryGame {
  const card = withCard ? cardState(game, held) : undefined;
  const tags = tagsOf(game, card);
  const sizeBytes = (game.base?.sizeBytes ?? 0) + (game.update?.sizeBytes ?? 0) + game.extras.reduce((sum, e) => sum + e.sizeBytes, 0);
  return {
    id: game.id,
    name: game.name,
    nameSource: "control",
    label: game.name,
    publisher: game.publisher,
    iconUrl: game.iconUrl,
    base: game.base ? { version: 0, display: game.update ? undefined : game.displayVersion } : undefined,
    update: game.update ? { version: game.update.version, release: releaseOf(game.update.version), display: game.displayVersion } : undefined,
    extras: { have: game.extras.length, known: game.extras.length },
    sizeBytes,
    folders: game.folders,
    files: (game.base ? 1 : 0) + (game.update ? 1 : 0) + game.extras.length,
    tags,
    group: group === "letter" ? letterOf(game.name) : group === "folder" ? game.folders[0] : group === "status" ? statusOf(tags) : "",
    card,
  };
}

const matches = (row: LibraryGame, game: MockGame, words: string[]) => {
  const hay = `${row.label} ${row.publisher} ${game.id} ${game.extras.map((e) => e.titleId).join(" ")} ${game.folders.join(" ")}`.toLowerCase();
  return words.every((w) => hay.includes(w));
};

const hasFilter = (row: LibraryGame, id: LibraryFilterId) => (id === "ready" ? row.tags.some((x) => x === "new_to_card" || x === "update_ready" || x === "extras_ready") : row.tags.includes(id as LibraryTag));

/** The engine's `library_list` over a made-up library: the first `revealed` games exist (a scan reveals them one batch at a time). */
export function queryMock(games: readonly MockGame[], revealed: number, query: LibraryQuery, card: ReadonlyMap<string, MockCardGame> | null, cardLabel: string | undefined, activeFolders: ReadonlySet<string>): LibraryList {
  const words = query.query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const counts = Object.fromEntries(ALL_IDS.map((id) => [id, 0])) as LibraryCounts;
  const folderCountMap = new Map<string, number>();
  const visible = games.slice(0, revealed).filter((g) => g.folders.some((f) => activeFolders.has(f)));
  let rows: Array<{ row: LibraryGame; game: MockGame }> = [];
  for (const game of visible) {
    const row = rowOf(game, card?.get(game.id), card !== null, query.group);
    if (!matches(row, game, words)) continue;
    game.folders.forEach((f) => folderCountMap.set(f, (folderCountMap.get(f) ?? 0) + 1));
    if (query.folder && !game.folders.includes(query.folder)) continue;
    counts.all += 1;
    for (const id of ALL_IDS) if (id !== "all" && hasFilter(row, id)) counts[id] += 1;
    if (query.filters.length > 0 && !query.filters.some((f) => hasFilter(row, f))) continue;
    rows.push({ row, game });
  }
  const groupRank = (key: string) => (query.group === "status" ? ["needs_attention", "ready", "complete"].indexOf(key) : query.group === "letter" && key === "#" ? 1 : 0);
  rows = rows.sort((a, b) => {
    const byGroup = query.group === "none" ? 0 : groupRank(a.row.group) - groupRank(b.row.group) || a.row.group.localeCompare(b.row.group);
    const bySort = query.sort === "size" ? b.row.sizeBytes - a.row.sizeBytes : query.sort === "newest" ? b.game.mtime - a.game.mtime : 0;
    return byGroup || bySort || a.row.label.localeCompare(b.row.label);
  });
  const groups: LibraryList["groups"] = [];
  if (query.group !== "none") {
    rows.forEach(({ row }, start) => {
      const last = groups[groups.length - 1];
      if (last && last.key === row.group) last.count += 1;
      else groups.push({ key: row.group, count: 1, start });
    });
  }
  return { total: visible.length, matched: rows.length, rows: rows.map((r) => r.row), counts, groups, folders: [...folderCountMap].map(([label, n]) => ({ label, games: n })), packages: visible.reduce((sum, g) => sum + (g.base ? 1 : 0) + (g.update ? 1 : 0) + g.extras.length, 0), namesPending: 0, card: cardLabel };
}

// ---- one game ------------------------------------------------------------------------------------------------------------------------------

const shortId = (id: string) => `…${id.slice(-4)}`;

export function detailMock(game: MockGame, held: MockCardGame | undefined, withCard: boolean): LibraryGameDetail {
  const row = rowOf(game, held, withCard, "none");
  const defaults = new Set(defaultParts(game, held).map((p) => p.titleId));
  const part = (p: MockPart, kind: "base" | "update" | "extra", number?: number): LibraryPart => {
    const cardVersion = kind === "base" ? held?.base : kind === "update" ? held?.patch : held?.addons.has(p.titleId) ? p.version : undefined;
    return {
      titleId: p.titleId,
      kind,
      number,
      shortId: shortId(p.titleId),
      version: p.version,
      release: kind === "update" ? releaseOf(p.version) : undefined,
      sizeBytes: p.sizeBytes,
      name: kind === "base" ? game.name : p.name,
      nameSource: kind === "base" ? "card" : p.name ? "library" : undefined,
      label: kind === "base" ? game.name : kind === "update" ? t("drawer.update.release", { n: releaseOf(p.version) ?? 0 }) : (p.name ?? t("extras.standin", { number: number ?? 0, id: shortId(p.titleId) })),
      inLibrary: true,
      folder: game.folders[0],
      file: `${kind === "base" ? "base" : kind === "update" ? "update" : `extra-${number}`}.nsp`,
      compressed: false,
      damaged: game.damaged && kind === "base",
      onCard: withCard ? cardVersion !== undefined : undefined,
      cardVersion,
      addable: withCard && !(game.damaged && kind === "base") && (cardVersion === undefined || (kind !== "extra" && p.version > cardVersion)),
      selectedByDefault: defaults.has(p.titleId),
    };
  };
  const extras = game.extras.map((e, i) => part(e, "extra", i + 1));
  const files: LibraryFile[] = [
    ...(game.base ? [{ path: `/mnt/server/${game.folders[0]}/${game.name}/base.nsp`, folder: game.folders[0], file: "base.nsp", sizeBytes: game.base.sizeBytes, kinds: ["base" as const], damaged: game.damaged, problem: game.damaged ? "Some of the file is missing" : undefined, compressed: false }] : []),
    ...(game.update ? [{ path: `/mnt/server/${game.folders[0]}/${game.name}/update.nsp`, folder: game.folders[0], file: "update.nsp", sizeBytes: game.update.sizeBytes, kinds: ["update" as const], damaged: false, compressed: false }] : []),
    ...game.extras.map((e, i) => ({ path: `/mnt/server/${game.folders[0]}/${game.name}/extra-${i + 1}.nsp`, folder: game.folders[0], file: `extra-${i + 1}.nsp`, sizeBytes: e.sizeBytes, kinds: ["extra" as const], damaged: false, compressed: false })),
  ];
  return {
    game: row,
    base: game.base ? part(game.base, "base") : undefined,
    update: game.update ? part(game.update, "update") : undefined,
    extras,
    extrasSummary: { have: extras.length, known: extras.length, sizeBytes: extras.reduce((sum, e) => sum + e.sizeBytes, 0), named: extras.filter((e) => e.name).length },
    files,
  };
}

// ---- choosing ------------------------------------------------------------------------------------------------------------------------------

export function selectMock(games: readonly MockGame[], card: ReadonlyMap<string, MockCardGame> | null, items: readonly LibrarySelectItem[]): LibrarySelection {
  const out: LibrarySelection = { games: [], refused: [], sizeBytes: 0, packageCount: 0 };
  for (const item of items) {
    const game = games.find((g) => g.id === item.applicationId);
    if (!game) {
      out.refused.push({ applicationId: item.applicationId, label: item.applicationId, code: "unknown_game" });
      continue;
    }
    const held = card?.get(game.id);
    const all = [game.base, game.update, ...game.extras].filter((p): p is MockPart => p !== undefined);
    const parts = item.titleIds && item.titleIds.length > 0 ? all.filter((p) => item.titleIds?.includes(p.titleId)) : defaultParts(game, held);
    if (parts.length === 0 || (game.damaged && parts.some((p) => p === game.base))) {
      out.refused.push({ applicationId: game.id, label: game.name, code: game.damaged ? "damaged" : !game.base && !held ? "no_game" : "nothing_to_add" });
      continue;
    }
    const kindOf = (p: MockPart): "base" | "update" | "extra" => (p === game.base ? "base" : p === game.update ? "update" : "extra");
    out.games.push({ applicationId: game.id, label: game.name, parts: parts.map((p) => ({ titleId: p.titleId, kind: kindOf(p), version: p.version, sizeBytes: p.sizeBytes })) });
    out.sizeBytes += parts.reduce((sum, p) => sum + p.sizeBytes, 0);
    out.packageCount += parts.length;
  }
  return out;
}
