// ./src/api/cachedApi.ts
/**
 * The one shared picture of the cards and the library: wraps any `GamesApi` (the real engine, the mock) so every screen reads through the same small store
 * (`dataStore.ts`). Screens still call `useGamesApi()`; what changed is that the same read is not asked of the engine twice.
 *
 * What is kept, how long, and what forgets it (nothing here is a rhythm of its own: nothing is read again because a screen opened, a tab changed or the window got focus):
 *
 * | read | kept until | forgotten by |
 * | care status (apps, start-up, firmware; the engine's own online answers come with it) | 20 minutes at most | Look again, a change to the card's start-up files, apps, boot menu or firmware, the card being plugged or unplugged |
 * | the games on the card, the card's space, the health report, the plans for updates | 20 minutes at most | Check again, a change to the games, the card being plugged or unplugged |
 * | the library's folders and the library list | 60 minutes at most | a folder edit, a library look-through |
 * | the waiting list | 2 minutes (it is a small file on this computer, and other tools add to it) | running or clearing it |
 *
 * The online release check is never started from here except by the person's own Look again (`refresh: true`); the engine keeps its own answers and asks a host at most every two minutes.
 * A card change forgets only the slices it affects: a game change does not forget the care status, and a homebrew or firmware change does not forget the games or the library.
 */
import type { GamesApi, ProgressListener } from "./gamesApi";
import type { CareStatusRequest } from "./careTypes";
import type { CardInfo, Game, LibraryFolders, LibraryQuery } from "./types";
import { createDataStore } from "./dataStore";
import type { DataStore, Slice, Spec } from "./dataStore";

const MINUTE = 60_000;
/** Card-derived answers: a safety net only (the card is not read again on a timer). */
export const CARD_MAX_AGE_MS = 20 * MINUTE;
export const LIBRARY_MAX_AGE_MS = 60 * MINUTE;
export const QUEUE_MAX_AGE_MS = 2 * MINUTE;

export interface CachedApi extends GamesApi {
  readonly store: DataStore;
  /** What the store already holds for a read that is one cached call (`() => api.cardHealth(id)`), or undefined: nothing is started, so a screen can draw at once. */
  peek<T>(read: () => Promise<T>): T | undefined;
  /** The same read, but the stored answer is skipped (the person pressed a button): one new read, shared by whoever asks at the same time. */
  fresh<T>(read: () => Promise<T>): Promise<T>;
}

const GAMES_SLICES: Slice[] = ["games", "space", "health", "plan", "library", "emummc", "undo"];
const CARE_SLICES: Slice[] = ["care", "facts", "firmware", "boot", "own", "undo", "health"];
const LIBRARY_SLICES: Slice[] = ["folders", "library", "plan"];

/** `changed` is the engine's hint that a folder's files are newer than the last look-through; absent means no hint. */
const changedLabels = (folders: LibraryFolders | undefined): string => (folders?.folders ?? []).filter((f) => f.changed === true).map((f) => f.label).sort().join(",");

export function withDataCache(inner: GamesApi, store: DataStore = createDataStore()): CachedApi {
  /** `card:LABEL` for a card, whichever way it was named (its id or its reference), so a write through one name forgets what was read through the other. */
  const refs = new Map<string, string>();
  const cardKey = (name: string): string => (name.startsWith("card:") ? name.toLowerCase() : (refs.get(name) ?? name));

  // A read that only looks at the store (`peek`), and a read that skips it (`fresh`): both are decided while the screen's one-line loader runs, synchronously.
  const never = new Promise<never>(() => undefined);
  let probe: { calls: number; found: boolean; hit: unknown } | null = null;
  let forcing = false;

  const cached = <T>(card: string | null, slice: Slice, parts: string, maxAgeMs: number, load: () => Promise<T>, shape?: (value: T) => T): Promise<T> => {
    const spec: Spec = { key: `${slice}|${card ?? "-"}|${parts}`, card, slice, maxAgeMs, force: forcing };
    if (probe) {
      probe.calls += 1;
      const hit = store.fresh<T>(spec.key, maxAgeMs);
      if (hit) {
        probe.found = true;
        probe.hit = shape ? shape(hit.value) : hit.value;
      }
      return never;
    }
    return store.read(spec, load);
  };

  const out: Partial<GamesApi> = {};
  // Every other method goes straight to the engine, but never while a screen is only peeking.
  const names = Object.keys(inner) as Array<keyof GamesApi>;
  for (const name of names) {
    if (typeof inner[name] !== "function" || String(name).startsWith("subscribe")) continue;
    (out as Record<string, unknown>)[name] = (...args: unknown[]) => {
      if (probe) {
        probe.calls += 1;
        return never;
      }
      return (inner[name] as (...a: unknown[]) => unknown)(...args);
    };
  }

  /** A write: whatever it did (or half did), the slices it affects are forgotten when it ends, and a read that began meanwhile is not kept. */
  const written =
    <K extends keyof GamesApi>(name: K, forget: (...args: Parameters<Extract<GamesApi[K], (...a: never[]) => unknown>>) => Array<{ card?: string | null; slices?: Slice[] }>) =>
    (async (...args: Parameters<Extract<GamesApi[K], (...a: never[]) => unknown>>) => {
      const matches = forget(...args);
      matches.forEach((m) => store.invalidate(m));
      try {
        return await (inner[name] as unknown as (...a: unknown[]) => Promise<unknown>)(...args);
      } finally {
        matches.forEach((m) => store.invalidate(m));
      }
    }) as unknown as GamesApi[K];

  // ---- the cards ---------------------------------------------------------------------------------
  out.listCards = async () => {
    const list: CardInfo[] = await inner.listCards();
    for (const c of list) refs.set(c.id, `card:${c.label}`.toLowerCase());
    // A card that appeared, vanished or changed identity loses what was stored for it; free space and health notes moving does not count.
    store.noteCards(list.map((c) => ({ id: cardKey(c.id), signature: [c.label, c.role, c.sizeBytes, c.writable, c.reason ?? "", c.isMain ? "main" : ""].join("|") })));
    return list;
  };

  // ---- reads --------------------------------------------------------------------------------------
  const gameListeners = new Map<string, Set<ProgressListener>>();
  out.listGames = (cardId, onProgress) => {
    const card = cardKey(cardId);
    const overlay = (games: Game[]) => inner.overlayGames?.(cardId, games) ?? games;
    if (probe) return cached(card, "games", "list", CARD_MAX_AGE_MS, () => inner.listGames(cardId), overlay);
    const listeners = gameListeners.get(card) ?? new Set<ProgressListener>();
    gameListeners.set(card, listeners);
    if (onProgress) listeners.add(onProgress);
    const done = cached(card, "games", "list", CARD_MAX_AGE_MS, () => inner.listGames(cardId, (event) => listeners.forEach((listener) => listener(event))));
    const settle = () => {
      if (onProgress) listeners.delete(onProgress);
    };
    done.then(settle, settle);
    return done.then(overlay);
  };
  out.cardGames = (cardId) => cached(cardKey(cardId), "facts", "games", CARD_MAX_AGE_MS, () => inner.cardGames(cardId));
  out.spaceReport = (cardId) => cached(cardKey(cardId), "space", "report", CARD_MAX_AGE_MS, () => inner.spaceReport(cardId));
  out.cardHealth = (cardId) => cached(cardKey(cardId), "health", "report", CARD_MAX_AGE_MS, () => inner.cardHealth(cardId));
  out.firmwareStatus = (cardId) => cached(cardKey(cardId), "firmware", "status", CARD_MAX_AGE_MS, () => inner.firmwareStatus(cardId));
  out.emummcGames = (cardId) => cached(cardKey(cardId), "emummc", "games", CARD_MAX_AGE_MS, () => inner.emummcGames(cardId));
  out.listUndo = (cardId) => cached(cardKey(cardId), "undo", "list", CARD_MAX_AGE_MS, () => inner.listUndo(cardId));
  out.careRuns = (card) => cached(cardKey(card), "undo", "runs", CARD_MAX_AGE_MS, () => inner.careRuns(card));
  out.bootMenuStatus = (card) => cached(cardKey(card), "boot", "status", CARD_MAX_AGE_MS, () => inner.bootMenuStatus(card));
  out.ownFilesStatus = (card) => cached(cardKey(card), "own", "status", CARD_MAX_AGE_MS, () => inner.ownFilesStatus(card));
  out.emummcBackups = (card) => cached(cardKey(card), "backups", "list", CARD_MAX_AGE_MS, () => inner.emummcBackups(card));
  out.listQueue = () => cached(null, "queue", "list", QUEUE_MAX_AGE_MS, () => inner.listQueue());

  out.careStatus = (request: CareStatusRequest, onProgress) => {
    if (!request.card) return probe ? (probe.calls++, never) : inner.careStatus(request, onProgress);
    const card = cardKey(request.card);
    const deep = request.deep === true;
    // Only the person's Look again (`refresh`) asks the online sources, and it always reads again; everything else uses what is stored or the engine's own saved answers.
    const was = forcing;
    forcing = forcing || request.refresh === true;
    try {
      return cached(card, "care", deep ? "deep" : "plain", CARD_MAX_AGE_MS, () => inner.careStatus(request, onProgress));
    } finally {
      forcing = was;
    }
  };

  // The library: while a look-through runs its lists change under it, so those reads go straight to the engine.
  let scanning = 0;
  out.libraryFolders = () => (scanning > 0 && !probe ? inner.libraryFolders() : cached(null, "folders", "list", LIBRARY_MAX_AGE_MS, () => inner.libraryFolders()));
  out.libraryList = (query: LibraryQuery) => {
    if (scanning > 0 && !probe) return inner.libraryList(query);
    return cached(query.cardId ? cardKey(query.cardId) : null, "library", JSON.stringify(query), LIBRARY_MAX_AGE_MS, () => inner.libraryList(query));
  };
  out.planUpdates = (cardId, exclude, options) => {
    // The plan is kept per card, per question and per state of the folders; a folder the engine says changed asks again.
    const hint = changedLabels(store.peekEntry<LibraryFolders>("folders|-|list")?.value);
    return cached(cardKey(cardId), "plan", `${JSON.stringify([exclude ?? [], options ?? {}])}|${hint}`, CARD_MAX_AGE_MS, () => inner.planUpdates(cardId, exclude, options));
  };

  // ---- writes -------------------------------------------------------------------------------------
  const games = (cardId: string) => [{ card: cardKey(cardId), slices: GAMES_SLICES }];
  const care = (card: string) => [{ card: cardKey(card), slices: CARE_SLICES }];
  out.runPlan = written("runPlan", (cardId) => games(cardId));
  out.undo = written("undo", (cardId) => games(cardId));
  out.careMakeCurrent = written("careMakeCurrent", (card) => care(card));
  out.careUndo = written("careUndo", (card) => care(card));
  out.careLeaveAlone = written("careLeaveAlone", (request) => care(request.card));
  out.bootMenuApply = written("bootMenuApply", (card) => care(card));
  out.bootMenuUndo = written("bootMenuUndo", (card) => care(card));
  out.ownFilesApply = written("ownFilesApply", (card) => care(card));
  out.ownFilesUndo = written("ownFilesUndo", (card) => care(card));
  out.ownFilesSave = written("ownFilesSave", (card) => care(card));
  out.emummcRestoreApply = written("emummcRestoreApply", (card) => [{ card: cardKey(card) }, { slices: ["backups" as Slice] }]);
  out.emummcBackup = written("emummcBackup", () => [{ slices: ["backups" as Slice] }]);
  out.emummcBackupVerify = written("emummcBackupVerify", () => [{ slices: ["backups" as Slice] }]);
  out.emummcBackupRecord = written("emummcBackupRecord", () => [{ slices: ["backups" as Slice] }]);
  out.runQueue = written("runQueue", () => [{ slices: [...GAMES_SLICES, ...CARE_SLICES, "queue" as Slice] }]);
  out.clearQueue = written("clearQueue", () => [{ slices: ["queue" as Slice] }]);
  out.saveLibrarySources = written("saveLibrarySources", () => [{ slices: LIBRARY_SLICES }]);
  out.saveLibraryFolders = written("saveLibraryFolders", () => [{ slices: LIBRARY_SLICES }]);
  out.scanLibrary = written("scanLibrary", () => [{ slices: LIBRARY_SLICES }]);
  // Only where the engine has the call: an older engine keeps it missing, so the screen leaves the button out.
  if (inner.libraryFolderRename) out.libraryFolderRename = written("libraryFolderRename", () => [{ slices: LIBRARY_SLICES }]);
  const scanFolders = written("scanLibraryFolders", () => [{ slices: LIBRARY_SLICES }]);
  out.scanLibraryFolders = async (options, onProgress) => {
    scanning += 1;
    try {
      return await scanFolders(options, onProgress);
    } finally {
      scanning -= 1;
    }
  };
  // The names list changed or a picture arrived: the games read their names and pictures again (and nothing else).
  const namesChanged = () => store.invalidate({ slices: ["games", "space"] });
  out.namesDbUpdate = async (options) => {
    const result = await inner.namesDbUpdate(options);
    if (result.changed) namesChanged();
    return result;
  };
  out.namesDbPictures = async (titleIds) => {
    const fetched = await inner.namesDbPictures(titleIds);
    if (fetched > 0) namesChanged();
    return fetched;
  };

  const peek = <T>(read: () => Promise<T>): T | undefined => {
    const mine = { calls: 0, found: false, hit: undefined as unknown };
    const before = probe;
    probe = mine;
    let result: unknown;
    try {
      result = read();
    } catch {
      /* a loader that throws while peeking has nothing stored */
    } finally {
      probe = before;
    }
    // Only a read that is exactly one stored call, handed back as it is, answers: a loader that does more than that cannot be answered from one slice.
    if (mine.calls === 1 && mine.found && result === never) return mine.hit as T;
    return undefined;
  };
  const fresh = <T>(read: () => Promise<T>): Promise<T> => {
    const was = forcing;
    forcing = true;
    try {
      return read();
    } finally {
      forcing = was;
    }
  };
  return Object.assign({ ...inner, ...out } as GamesApi, { store, peek, fresh });
}
