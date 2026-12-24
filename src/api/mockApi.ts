// ./src/api/mockApi.ts
/** In-memory engine used by tests, `?mock=1` and browser development. Behaves like the real one: plans, refusals, undo. */
import type { AddSelection, GamesApi, ProgressListener } from "./gamesApi";
import { UiErrorException } from "./gamesApi";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { moveSteps } from "./realMap";
import { extraLine } from "./partLabel";
import { mapClonePlan, toRustCloneRequest } from "./cloneMap";
import { MockCloneRefusal, mockClonePlan } from "./cloneMock";
import { mapCloneError } from "./errors";
import { cardBeats, libraryBeats, play, playGames, updateBeats } from "./mockLoading";
import type { Narration } from "./mockLoading";
import { createBootMock } from "./mockBoot";
import { withCheckBytes } from "./checkMap";
import { buildMockGamesCheck, mockCheckEvents } from "./mockGamesCheck";
import type { MockCheckOutcome } from "./mockGamesCheck";
import { createOwnMock } from "./mockOwn";
import { createStorageMock } from "./mockStorage";
import { careBeats, mockCareCards, mockCareStatus, mockIcon, mockOnline } from "./mockCare";
import type { CareOnline, CareScenario } from "./mockCare";
import { mockCareApplied, mockCarePlan, mockCareUndone, mockCareWorkBeats, mockIsRemoval, mockRemovals } from "./mockCareChange";
import { createHealthFixes } from "./mockHealthFixes";
import { MOCK_RESTORE_HASH, createMockRepository, mockApplyBeats, mockBackupBeats, mockCheckBeats, mockCompareBeats, mockLayoutRefusal, mockRestoreApplied, mockRestorePlan } from "./mockBackups";
import type { MockBackupsKind } from "./mockBackups";
import type { CareLeaveAloneView, CarePlan } from "./careTypes";
import { buildMockCard, buildMockLibrary, buildReinstallLibrary, detailMock, mockFolders, queryMock, selectMock } from "./mockLibrary";
import { buildArchivedLibrary, withOffline } from "./mockArchived";
import { isLibraryKey, selectionKey } from "./libraryKeys";
import { MOCK_DRIVE, answerContents, folderRows } from "./mockFolderContents";
import { artwork, buildArchivedGames, buildCards, buildGames, buildSysnandCapability, buildSysnandCard, buildSysnandEmummcGames, buildSysnandGames, buildSysnandHealth, buildGameWith99Extras, buildGameWithExtras, buildPartlyArchivedGame, buildHealth, buildSources, withArchivedUpdate, MOCK_NOW } from "./mockData";
import type {
  AppUpdateInfo,
  AppUpdateResult,
  RepairChoice,
  RepairPlan,
  CardInfo,
  ClonePlan,
  FoundGame,
  Game,
  GameDetail,
  GamePart,
  CardGames,
  HealthReport,
  LibraryFolderEdit,
  LibraryFolder,
  LibraryFolders,
  LibraryScanSummary,
  LibrarySelectItem,
  LibrarySource,
  NamesDb,
  Plan,
  PlanItem,
  QueueEntry,
  QueueOutcome,
  RemoveItem,
  RemoveOptions,
  SpaceCheck,
  RunResult,
  SpaceReport,
  StorageKind,
  UndoEntry,
} from "./types";

const GB = 1_000_000_000;
const MB = 1_000_000;

export interface MockOptions {
  /** Milliseconds each fake step takes; tests pass 0. */
  delayMs?: number;
  /** Fail the next run with this error kind (to test the error screens). */
  failNextRun?: "card_removed" | "no_space" | "helper_missing" | "helper_outdated" | "damaged";
  /** The first combined update with the emuMMC route puts the card's files on and then stops before the firmware goes in (the "partly updated" error). */
  careSystemStops?: boolean;
  /** Whether the console key file is found (default yes): without it the offline emuMMC route is refused in three parts before anything is downloaded. */
  careKeys?: boolean;
  /** The backups the Backups screen finds: several (default: one checked, one never checked, one from another console, one with no record), none, only ones of the wrong size, one checked, or one never checked. */
  backups?: MockBackupsKind;
  /** Free space where backups are kept (to test the space rule); default is plenty. */
  backupFreeBytes?: number;
  helperInstalled?: boolean;
  /** Free space of the test card in bytes (to test the space check); default is the demo card's. */
  freeBytes?: number;
  /** Like the engine, Update my games leaves out the updates the card has no room for and counts them (default: they stay in the plan, which then shows the space check). */
  leaveOutNoRoom?: boolean;
  /** Free space where NSP copies go (to test the export check). */
  exportFreeBytes?: number;
  /** What the app's own update check answers (default: up to date). */
  appUpdate?: Partial<AppUpdateInfo>;
  /** Plays scans slowly, with progress and discoveries (about 1.5 to 2 seconds), so the loading scenes can be seen in the browser preview. */
  paced?: boolean;
  /** Games in the made-up library (default 520 when paced, as in the browser preview, otherwise 24 so tests stay quick). */
  libraryGames?: number;
  /** Whether the game folders have already been looked through (default: not when paced, so the preview shows the first scan filling the list). */
  libraryScanned?: boolean;
  /** Start with no game folders at all (the centred "Add a folder" state). */
  libraryEmpty?: boolean;
  /** Game folders (by label) that were never looked through: their games are not listed and the row says "Not looked through yet" until a scan runs. */
  libraryUnscannedFolders?: string[];
  /** Game folders that do not answer (by label; default: the USB drive, as always). A test names others, or none, to force "folder unreachable" or a plain "not in your folders". */
  libraryOffline?: string[];
  /** Game folders (by label) that look different from when they were last looked through (the row says so and offers "Look through this folder"). */
  libraryChangedFolders?: string[];
  /** How long ago the game folders were last looked through, in seconds (default two hours; a scan in this session makes it "just now"). */
  libraryAgeSeconds?: number;
  /** The Game names database has not been downloaded yet (the panel offers "Get the list"). */
  namesDbEmpty?: boolean;
  /** Looking at the Game names list finds nobody (offline). */
  namesOffline?: boolean;
  /** What My SD shows for the test card: things to update (default) or nothing to do. */
  careScenario?: CareScenario;
  /** How many files the demo test card's firmware folder already holds (default none): a plan for the firmware then needs the person's approval to empty it. */
  firmwareFolderFiles?: number;
  /** Whether the demo cards have an emuMMC partition (default yes): the firmware then goes into the emuMMC offline; without one it goes in the firmware folder for Daybreak. */
  careEmummc?: boolean;
  /** How the online facts behave: fine (default), limited by GitHub, or offline. */
  careOnline?: CareOnline;
  /** Adds an empty card to the made-up cards (on by default in the browser preview, off in tests). */
  extraCards?: boolean;
  /** What "Check my games" finds on the made-up cards: one damaged add-on and one game missing a file (`mixed`, the default) or nothing wrong (`good`). */
  gamesCheck?: MockCheckOutcome;
  /** Milliseconds between the steps of a games check (default: a calm pace in the browser preview, none in tests; tests that stop a check or look at its progress set it). */
  gamesCheckStepMs?: number;
  /** Card health lists "Whether a game file is damaged" among the checks that could not run, as the engine does until Check my games has been run (default: not listed). */
  healthNotHashed?: boolean;
  /** Adds a card shaped like the owner's real SWITCH2: its games live in the console's own storage (the app only shows them) and its emuMMC keeps none (`?mock=1&card=switch2`). */
  switch2Card?: boolean;
}

const LIBRARY_ONLY: Array<[string, string, number]> = [
  ["Treasure Tides", "Blue Door", 2.4],
  ["Pet Parade", "Meadow Games", 1.1],
  ["Hero Hall", "Candy Peak Games", 3.6],
  ["Volcano Run", "Fossil Fun", 0.7],
];

export function createMockApi(options: MockOptions = {}): GamesApi {
  const delay = options.delayMs ?? 120;
  const leaveOutNoRoom = options.leaveOutNoRoom === true;
  let failNext = options.failNextRun;
  let stopSystem = options.careSystemStops === true;
  const helperInstalled = options.helperInstalled ?? true;
  const cards = buildCards();
  const backupRepo = createMockRepository({ kind: options.backups ?? "several", noEmummc: options.careEmummc === false, freeBytes: options.backupFreeBytes });
  if (options.paced || options.extraCards) cards.splice(1, 0, { id: "card-blank", label: "NEWCARD", role: "test_card", sizeBytes: 128 * GB, freeBytes: 127 * GB, health: "ok", writable: true });
  if (options.freeBytes !== undefined) {
    const test = cards.find((c) => c.id === "card-test");
    if (test) test.freeBytes = options.freeBytes;
  }
  const gamesByCard = new Map<string, Game[]>([
    ["card-test", [...buildGames().slice(0, 12).map((g) => (g.name === "Ninja Noodle Run" ? withArchivedUpdate(g) : g)), buildPartlyArchivedGame(), buildGameWithExtras(), buildGameWith99Extras(), ...buildArchivedGames()]],
    ["card-main", [...buildGames(), ...buildArchivedGames(3)]],
    ["card-rcm", []],
    ["card-blank", []],
  ]);
  if (options.switch2Card) {
    cards.push(buildSysnandCard());
    gamesByCard.set("card-switch2", buildSysnandGames());
  }
  /** The engine's capability rule: only a card whose games live in the console's own storage cannot be changed. */
  const capabilityOf = (id: string): CardGames => (id === "card-switch2" ? buildSysnandCapability() : { home: "emummc", canList: true, canChange: true, canInstall: true, emummcUsable: true, why: null, sysnandFiles: 0, sysnandBytes: 0, keysSource: "card_file", consoleFingerprint: "7F3A-9C21-04D8-B3E6" });
  let namesDb: NamesDb = options.namesDbEmpty
    ? { state: "not_downloaded", entries: 0, picturesListed: 0, picturesCached: 0, downloadMegabytes: 26, keepUpToDate: true, fetchPictures: false, autoCheckDue: true }
    : { state: "ready", entries: 29_774, picturesListed: 19_601, picturesCached: 0, updatedAt: "2026-12-01T09:12:00.000Z", checkedAt: "2026-12-02T08:30:00.000Z", ageDays: 1, downloadMegabytes: 26, keepUpToDate: true, fetchPictures: false, autoCheckDue: false, lastAttemptOk: true };
  let sources = buildSources();
  // The made-up game library: a scan reveals its games batch by batch, the same way the real engine fills its index.
  const lib = buildMockLibrary(options.libraryGames ?? (options.paced ? 520 : 24));
  const cardHeld = buildMockCard(lib);
  let libRevealed = options.libraryScanned ?? !options.paced ? lib.length : 0;
  let libScanned = libRevealed > 0;
  const unscannedFolders = new Set(options.libraryUnscannedFolders ?? []);
  let libScanAt = Math.floor(Date.now() / 1000) - (options.libraryAgeSeconds ?? 7200);
  // The folder manager: each folder is looked through on its own too, a folder can be given a new name (the made-up games keep the name they were made with), and opening one is recorded.
  const changedFolders = new Set(options.libraryChangedFolders ?? []);
  const folderScanAt = new Map<string, number>();
  const originalLabel = new Map<string, string>();
  const originOf = (label: string) => originalLabel.get(label) ?? label;
  let libFolders: LibraryFolderEdit[] = options.libraryEmpty ? [] : mockFolders(lib, true, null).map((f) => ({ label: f.label, path: f.path, purpose: f.purpose, enabled: f.enabled, priority: f.priority }));
  /** What each remembered selection stands for (`librarySelect`): the parts of a game, so an install again can put an archived part back. */
  const libSelections = new Map<string, { name: string; iconUrl?: string; sizeBytes: number; what: string; hasBase: boolean; applicationId: string; parts: Array<{ titleId: string; sizeBytes: number }> }>();
  /** Files the library holds for a few archived parts of games on the test card (they answer `libraryGame` and `librarySelect` only). */
  const reinstallLib = buildReinstallLibrary();
  /** What the game folders hold of the archived games on the cards (answers `libraryList` only when the Archived list asks, `libraryGame` and `librarySelect`). */
  const archivedLib = buildArchivedLibrary(buildArchivedGames());
  const offlineFolders = new Set(options.libraryOffline ?? ["USB drive"]);
  const plans = new Map<string, { plan: Plan; apply: () => void; revert?: () => void }>();
  const reverts = new Map<string, () => void>();
  const exportDirs = new Map<string, string[]>();
  let tidy = true;
  /** The tidy-ups Card health offers besides the console's (the memory card's empty folders, the old signature patches). */
  const fixes = createHealthFixes();
  const repaired = new Set<string>();
  const updateListeners = new Set<(info: AppUpdateInfo) => void>();
  let queue: QueueEntry[] = [
    { id: 1, what: t("queue.what.install", { name: "Hero Hall" }), cardLabel: "SWITCHTEST", state: "waiting", attempts: 0 },
    { id: 2, what: t("queue.what.move.card", { name: "Pocket Quest Heroes" }), cardLabel: "SWITCHTEST", state: "finishing", attempts: 1, note: "needs attention: tidying the old storage failed" },
    { id: 3, what: t("queue.what.uninstall", { name: "Bug Safari" }), cardLabel: "SWITCHTEST", state: "done", attempts: 1 },
  ];
  const undoByCard = new Map<string, UndoEntry[]>();
  // Cards "made current" in this session (the status then shows nothing to do) and the plans that were made.
  const careApplied = new Map<string, { run: string; plan: CarePlan }>();
  const carePlans = new Map<string, CarePlan>();
  /** What each card's record says to leave alone (card label to ids), remembered for the session like the real card's record. */
  const careLeftAlone = new Map<string, Set<string>>();
  /** Runs that only changed the record: Undo puts the old set back. */
  const leftAloneRuns = new Map<string, { label: string; before: Set<string> }>();
  const leftSet = (label: string) => careLeftAlone.get(label) ?? new Set<string>();
  /** The apps a confirmed removal took off each card (card label to ids): they read as not on the card until the removal is undone. */
  const careTaken = new Map<string, Set<string>>();
  /** Removal runs (run id to the card and the plan), so Undo puts the apps back. */
  const removalRuns = new Map<string, { label: string; plan: CarePlan }>();
  const takenSet = (label: string) => careTaken.get(label) ?? new Set<string>();
  const boot = createBootMock(() => options.careEmummc !== false);
  const own = createOwnMock();
  const mockOwnCard = (cardRef: string) => {
    const label = cardRef.replace(/^card:/, "");
    const found = cards.find((c) => c.label === label);
    if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
    return found;
  };
  /** The firmware a change put in a card's firmware folder (card label to version). */
  const firmwarePlaced = new Map<string, string>();
  const listeners = new Set<(c: CardInfo[]) => void>();
  let cancelled = false;
  let counter = 0;
  const nextId = (prefix: string) => `${prefix}-${(counter += 1)}`;

  const sleep = (ms: number) => (ms > 0 ? new Promise<void>((r) => setTimeout(r, ms)) : Promise.resolve());
  const storage = createStorageMock((ms) => sleep(Math.min(ms, delay)));
  const progressListeners = new Set<ProgressListener>();
  const narrate = (onProgress?: ProgressListener): Narration => ({
    emit: (p) => {
      onProgress?.(p);
      progressListeners.forEach((l) => l(p));
    },
    step: () => (options.paced ? sleep(50) : Promise.resolve()),
    paced: options.paced === true,
  });
  const card = (id: string): CardInfo => {
    const found = cards.find((c) => c.id === id);
    if (!found) throw new UiErrorException({ kind: "card_removed", subject: id });
    return found;
  };
  const gamesOf = (id: string) => gamesByCard.get(id) ?? [];

  function protect(cardId: string) {
    if (!card(cardId).writable) throw new UiErrorException({ kind: "protected", subject: card(cardId).label });
  }
  /** The engine refuses to change games it cannot reach (same three parts on every face). */
  function requireCanChange(cardId: string) {
    if (!capabilityOf(cardId).canChange) throw new UiErrorException({ kind: "games_not_changeable", subject: card(cardId).label });
  }

  /** The space check: what is needed against the card's free space, and what to leave out (biggest first). */
  function spaceFor(cardId: string, storage: StorageKind, chosen: Array<{ id: string; name: string; sizeBytes: number }>): SpaceCheck {
    const free = card(cardId).freeBytes;
    const needed = chosen.reduce((sum, c) => sum + c.sizeBytes, 0);
    if (free === null) return { storage, neededBytes: needed, freeBytes: null, overByBytes: 0, fits: true, suggestions: [] };
    const over = Math.max(0, needed - free);
    const suggestions: SpaceCheck["suggestions"] = [];
    let saved = 0;
    for (const c of [...chosen].sort((a, b) => b.sizeBytes - a.sizeBytes)) {
      if (saved >= over) break;
      suggestions.push(c);
      saved += c.sizeBytes;
    }
    return { storage, neededBytes: needed, freeBytes: free, overByBytes: over, fits: over === 0, suggestions };
  }

  function makePlan(cardId: string, kind: Plan["kind"], items: PlanItem[], added: number, freed: number, apply: () => void, extra: Partial<Plan> = {}, revert?: () => void): Plan {
    const c = card(cardId);
    const plan: Plan = {
      id: nextId("plan"),
      kind,
      items,
      bytesAdded: added,
      bytesFreed: freed,
      freeAfterBytes: (c.freeBytes ?? 0) - added + freed,
      refusals: [],
      warnings: [],
      changesCard: true,
      needsHelper: !helperInstalled,
      details: [`plan ${kind}`, `${items.length} item(s)`],
      ...extra,
    };
    if (plan.freeAfterBytes < 0) plan.refusals.push({ code: "no_space" });
    plans.set(plan.id, { plan, apply, revert });
    return plan;
  }

  const api: GamesApi = {
    async listCards() {
      await sleep(delay / 2);
      return cards.map((c) => ({ ...c }));
    },
    async listGames(cardId, onProgress) {
      await sleep(delay);
      card(cardId);
      const list = gamesOf(cardId).map((g) => ({ ...g }));
      await playGames(list, narrate(onProgress), sleep);
      return list;
    },
    async cardGames(cardId) {
      await sleep(delay / 4);
      card(cardId);
      return capabilityOf(cardId);
    },
    async careCards() {
      await sleep(delay / 2);
      return mockCareCards(cards, new Date().toISOString(), (label) => careApplied.has(label) || (options.careScenario === "current" && label === "SWITCHTEST"), options.careEmummc !== false);
    },
    async careStatus(request, onProgress) {
      const label = request.card.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      const narration = narrate(onProgress);
      if (options.paced) {
        for (const event of careBeats(found, request.refresh)) {
          narration.emit(event);
          await sleep(110);
        }
      } else {
        await sleep(delay);
      }
      const now = new Date().toISOString();
      const status = mockCareStatus(found, careApplied.has(label) ? "current" : (options.careScenario ?? "updates"), request.deep === true, now, firmwarePlaced.get(label) ?? null, options.careEmummc !== false, leftSet(label), takenSet(label));
      return { looked_at: now, write_lock: mockCareCards(cards, now).write_lock, online: mockOnline(options.careOnline ?? "ok", request.refresh), cards: [status] };
    },
    async iconGet(request) {
      await sleep(options.paced ? 40 : 0);
      return mockIcon(request);
    },
    async carePlan(request, onProgress) {
      const label = request.card.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label, detail: `${label} is the main card, and this app does not change it while it is being tested.` });
      const narration = narrate(onProgress);
      narration.emit({ stage: "plan", message: t("care.plan.finding") });
      await sleep(options.paced ? 500 : delay);
      const now = new Date().toISOString();
      // The engine reads the emuMMC's firmware itself when the card has an emuMMC and the keys are found (it decides whether the firmware is behind).
      const deep = options.careEmummc !== false && options.careKeys !== false;
      // A tidy-up from Card health plans only itself.
      const tidied = fixes.plan(mockCareStatus(found, careApplied.has(label) ? "current" : (options.careScenario ?? "updates"), deep, now, firmwarePlaced.get(label) ?? null, options.careEmummc !== false, leftSet(label), takenSet(label)), request, now);
      if (tidied) {
        carePlans.set(tidied.plan_hash, tidied);
        return tidied;
      }
      const plan = mockCarePlan(mockCareStatus(found, careApplied.has(label) ? "current" : (options.careScenario ?? "updates"), deep, now, firmwarePlaced.get(label) ?? null, options.careEmummc !== false, leftSet(label), takenSet(label)), request, now, firmwarePlaced.get(label) ?? null, options.firmwareFolderFiles ?? 0, options.careKeys !== false);
      carePlans.set(plan.plan_hash, plan);
      return plan;
    },
    async careMakeCurrent(cardRef, planHash, onProgress) {
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label });
      const plan = carePlans.get(planHash);
      if (!plan) throw new UiErrorException({ kind: "card_changed", detail: "There is no saved plan with that hash." });
      const narration = narrate(onProgress);
      const beats = mockCareWorkBeats(plan, { get: t("care.work.get"), write: t("care.work.write"), checked: t("care.work.checked") });
      const names = beats.length === 4 ? [t("care.work.get"), t("care.work.write"), t("care.work.system"), t("care.work.checked")] : [t("care.work.get"), t("care.work.write"), t("care.work.checked")];
      for (let step = 0; step < beats.length; step += 1) {
        narration.emit({ stage: `step-${step}`, message: names[step], done: step, total: beats.length });
        for (const beat of beats[step]) {
          narration.emit({ ...beat, stage: beat.stage, done: step, total: beats.length });
          await sleep(options.paced ? 260 : 0);
        }
        if (failNext && step === 1) {
          const kind = failNext;
          failNext = undefined;
          throw new UiErrorException({ kind, subject: found.label, detail: "the mock engine was told to fail here" });
        }
        if (stopSystem && step === 1 && plan.firmware?.route === "emummc") {
          // The card's files went on; the firmware step stopped before the writer began, so the emuMMC is exactly as it was.
          stopSystem = false;
          throw new UiErrorException({ kind: "partly_updated", subject: found.label, detail: "The card's files were updated (run 20261201-180001), but the firmware could not be put into the emuMMC: the card no longer matches the delta (it was used or changed since the delta was built).", stillSafe: "The emuMMC is exactly as it was (the writer checks the old bytes of every area and saves them before it writes).", hint: "The card still starts on its old firmware with the new files. Plan again to try the firmware once more, or put the files back with Undo." });
        }
      }
      const run = `20261128-1800${carePlans.size}-${planHash.slice(0, 8)}`;
      if (fixes.isTidy(plan)) return fixes.apply(plan, run);
      // A removal only takes its apps off the card: nothing else becomes current, and Undo puts the apps back.
      if (mockIsRemoval(plan)) {
        removalRuns.set(run, { label, plan });
        careTaken.set(label, new Set([...takenSet(label), ...mockRemovals(plan).map((s) => s.id)]));
        return mockCareApplied(plan, run);
      }
      careApplied.set(label, { run, plan });
      if (plan.firmware) firmwarePlaced.set(label, plan.firmware.version);
      return mockCareApplied(plan, run);
    },
    async careLeaveAlone(request) {
      const label = request.card.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label, detail: `${label} is the main card, and this app does not change it while it is being tested.` });
      await sleep(options.paced ? 300 : delay / 2);
      const status = mockCareStatus(found, careApplied.has(label) ? "current" : (options.careScenario ?? "updates"), options.careEmummc !== false && options.careKeys !== false, new Date().toISOString(), firmwarePlaced.get(label) ?? null, options.careEmummc !== false, leftSet(label), takenSet(label));
      const name = request.item === "atmosphere" ? "Atmosphere" : request.item === "hekate" ? "Hekate" : request.item === "system_software" ? "Firmware" : (status.apps.items.find((a) => a.id === request.item)?.name ?? "");
      const present = request.item === "atmosphere" || request.item === "hekate" || request.item === "system_software" || status.apps.items.some((a) => a.id === request.item && a.installed);
      if (!present) throw new UiErrorException({ kind: "refused", subject: label, detail: `${name || request.item} is not on this card, so there is nothing to leave alone.`, stillSafe: "Nothing was changed.", hint: "Leave alone only what is on the card." });
      const leave = request.stop !== true;
      const before = new Set(leftSet(label));
      const view = (changed: boolean, run: string | null): CareLeaveAloneView => ({ card: `card:${label}`, item: request.item, name, leave_alone: leave, changed, dry_run: request.dry_run === true, undo_id: run, summary: changed ? (leave ? `${name} will be left alone.` : `${name} is no longer left alone.`) : `${name} is already as asked. Nothing was changed.` });
      if (before.has(request.item) === leave) return view(false, null);
      if (request.dry_run) return view(false, null);
      const next = new Set(before);
      if (leave) next.add(request.item);
      else next.delete(request.item);
      careLeftAlone.set(label, next);
      const run = `leave-${(counter += 1)}`;
      leftAloneRuns.set(run, { label, before });
      return view(true, run);
    },
    async careUndo(cardRef, runId) {
      const label = cardRef.replace(/^card:/, "");
      if (own.owns(runId)) {
        await sleep(options.paced ? 400 : delay);
        return own.undo(cardRef, runId);
      }
      const tidied = fixes.undo(cardRef, runId);
      if (tidied) {
        await sleep(options.paced ? 400 : delay);
        return tidied;
      }
      const removal = removalRuns.get(runId);
      if (removal) {
        await sleep(options.paced ? 400 : delay);
        const back = takenSet(removal.label);
        for (const step of mockRemovals(removal.plan)) back.delete(step.id);
        careTaken.set(removal.label, back);
        removalRuns.delete(runId);
        return mockCareUndone(cardRef, runId, removal.plan);
      }
      const record = leftAloneRuns.get(runId);
      if (record) {
        careLeftAlone.set(record.label, record.before);
        leftAloneRuns.delete(runId);
        return mockCareUndone(cardRef, runId, undefined);
      }
      const done = careApplied.get(label);
      if (!done || done.run !== runId) throw new UiErrorException({ kind: "card_changed", detail: "There is no such run to put back." });
      await sleep(options.paced ? 400 : delay);
      careApplied.delete(label);
      if (done.plan.firmware) firmwarePlaced.delete(label);
      return mockCareUndone(cardRef, runId, done.plan);
    },
    async careRuns(cardRef) {
      const label = cardRef.replace(/^card:/, "");
      const done = careApplied.get(label);
      const ownRuns = own.undoable(cardRef).map((r) => ({ run: r.run, plan_hash: r.hash, card: label, state: "applied", started_at: new Date().toISOString(), finished_at: new Date().toISOString(), files_changed: r.files, themes_switched_off: 0, can_undo: true }));
      const bootRuns = boot.undoable(cardRef).map((r) => ({ run: r.run, plan_hash: r.hash, card: label, state: "applied", started_at: new Date().toISOString(), finished_at: new Date().toISOString(), files_changed: 1, themes_switched_off: 0, can_undo: true }));
      const removalList = [...removalRuns.entries()].filter(([, r]) => r.label === label).map(([run, r]) => ({ run, plan_hash: r.plan.plan_hash, card: label, state: "applied", started_at: new Date().toISOString(), finished_at: new Date().toISOString(), files_changed: mockRemovals(r.plan).reduce((n, s) => n + s.changes_total, 0), themes_switched_off: 0, can_undo: true }));
      return { card: cardRef, runs: [...removalList.reverse(), ...ownRuns.reverse(), ...bootRuns.reverse(), ...(done ? [{ run: done.run, plan_hash: done.plan.plan_hash, card: label, state: "applied", started_at: new Date().toISOString(), finished_at: new Date().toISOString(), files_changed: 40, themes_switched_off: done.plan.themes.length, can_undo: true, system_software: done.plan.firmware?.route === "emummc" ? ("applied" as const) : null, system_software_target: done.plan.firmware?.route === "emummc" ? done.plan.firmware.version : null }] : [])], unfinished: [] };
    },
    async emummcBackups(cardRef) {
      await sleep(options.paced ? 300 : delay / 2);
      const label = cardRef.replace(/^card:/, "");
      if (!cards.some((c) => c.label === label)) throw new UiErrorException({ kind: "card_removed", subject: label });
      return backupRepo.list(label);
    },
    async emummcBackupPlan(cardRef, reason = "manual") {
      await sleep(options.paced ? 300 : delay / 2);
      const label = cardRef.replace(/^card:/, "");
      if (!cards.some((c) => c.label === label)) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (backupRepo.noEmummc) throw new UiErrorException({ kind: "no_emummc", subject: label, detail: `card:${label} has no emuMMC to back up, neither on its own partition nor as files.`, hint: "choose a card that has an emuMMC, or make one with Hekate on the console", stillSafe: "Nothing was read or written, and no card was changed." });
      return backupRepo.plan(label, reason);
    },
    async emummcBackup(cardRef, planHash, reason, onProgress) {
      const label = cardRef.replace(/^card:/, "");
      if (!cards.some((c) => c.label === label)) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (planHash !== backupRepo.plan(label, reason).plan_hash) throw new UiErrorException({ kind: "card_changed", detail: "The plan is not the one that was shown." });
      const narration = narrate(onProgress);
      cancelled = false;
      for (const beat of mockBackupBeats()) {
        narration.emit(beat);
        await sleep(options.paced ? 500 : 0);
        if (cancelled) throw new UiErrorException({ kind: "cancelled", detail: "It was stopped, and the unfinished copy was deleted.", stillSafe: "Nothing was written to any card, and nothing on the console's own storage was touched." });
      }
      return backupRepo.add(label, reason);
    },
    async emummcBackupVerify(image, onProgress) {
      const narration = narrate(onProgress);
      cancelled = false;
      for (const beat of mockCheckBeats("backup_verify")) {
        narration.emit(beat);
        await sleep(options.paced ? 400 : 0);
        if (cancelled) throw new UiErrorException({ kind: "cancelled", detail: "It was stopped." });
      }
      return backupRepo.verify(image);
    },
    async emummcBackupRecord(image, onProgress) {
      const narration = narrate(onProgress);
      cancelled = false;
      for (const beat of mockCheckBeats("backup_record")) {
        narration.emit(beat);
        await sleep(options.paced ? 400 : 0);
        if (cancelled) throw new UiErrorException({ kind: "cancelled", detail: "It was stopped." });
      }
      return backupRepo.record(image);
    },
    async emummcRestorePlan(cardRef, image, onProgress) {
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label, detail: `${label} is the main card, and this app does not change it while it is being tested.` });
      const listed = backupRepo.find(image);
      const listing = backupRepo.list(label).images.find((i) => i.path === image);
      // The engine refuses a layout that does not fit before it compares anything.
      if (listing?.layout && listing.layout !== "ok") throw new UiErrorException({ kind: "refused", subject: label, ...mockLayoutRefusal(listing.layout, cardRef) });
      const narration = narrate(onProgress);
      cancelled = false;
      for (const beat of mockCompareBeats()) {
        narration.emit(beat);
        await sleep(options.paced ? 700 : 0);
        if (cancelled) throw new UiErrorException({ kind: "cancelled", detail: "cancelled by the caller" });
      }
      return mockRestorePlan(cardRef, listing ?? listed, image);
    },
    async emummcRestoreApply(cardRef, image, planHash, confirmation, onProgress) {
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label });
      if (planHash !== MOCK_RESTORE_HASH) throw new UiErrorException({ kind: "card_changed", detail: "The plan is not the one that was shown." });
      const listing = backupRepo.list(label).images.find((i) => i.path === image);
      const plan = mockRestorePlan(cardRef, listing, image);
      // The engine asks for the stronger confirmation again at write time: the name typed and the tick.
      if (plan.guard.strong_confirmation && (!confirmation?.acknowledge || confirmation.name.trim() !== plan.guard.confirm_name)) {
        throw new UiErrorException({ kind: "card_changed", detail: `${plan.guard.sentence} ${plan.guard.reason}`, hint: "run it again with the card's name typed and the tick", stillSafe: "Nothing was written." });
      }
      const narration = narrate(onProgress);
      cancelled = false;
      for (const beat of mockApplyBeats(plan)) {
        narration.emit(beat);
        await sleep(options.paced ? 500 : 0);
        if (cancelled && (beat.stage === "compare" || beat.stage === "build")) throw new UiErrorException({ kind: "cancelled", detail: "cancelled by the caller" });
      }
      const applied = mockRestoreApplied(plan);
      // The safety copy is listed under Saved copies for this card, named by what it was.
      const entry: UndoEntry = { id: applied.undo_file ?? "undo", createdAt: Math.floor(Date.now() / 1000), description: t("undo.entry.emummc.restore"), sizeBytes: plan.bytes_to_write, canUndo: true, status: "ready" };
      undoByCard.set(found.id, [entry, ...(undoByCard.get(found.id) ?? [])]);
      return applied;
    },
    async bootMenuStatus(cardRef) {
      await sleep(options.paced ? 300 : delay / 2);
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      return boot.status(cardRef, found.writable, found.reason === "main");
    },
    async bootMenuPlan(cardRef, change) {
      await sleep(options.paced ? 300 : delay / 2);
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label, detail: `${label} is the main card, and this app does not change it while it is being tested.`, stillSafe: "Nothing was changed on your card." });
      return boot.plan(cardRef, change);
    },
    async bootMenuApply(cardRef, planHash, onProgress) {
      const label = cardRef.replace(/^card:/, "");
      const found = cards.find((c) => c.label === label);
      if (!found) throw new UiErrorException({ kind: "card_removed", subject: label });
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: label });
      const narration = narrate(onProgress);
      const names = [t("boot.work.save"), t("boot.work.write"), t("boot.work.check")];
      for (const [n, message] of names.entries()) {
        narration.emit({ stage: `step-${n}`, message, done: n, total: names.length });
        await sleep(options.paced ? 300 : 0);
      }
      try {
        return boot.apply(cardRef, planHash);
      } catch {
        throw new UiErrorException({ kind: "card_changed", detail: "There is no saved plan with that hash.", stillSafe: "Nothing was written to your card." });
      }
    },
    async bootMenuUndo(cardRef, runId, onProgress) {
      const narration = narrate(onProgress);
      narration.emit({ stage: "restore", message: t("boot.undo.working"), done: 0, total: 1 });
      await sleep(options.paced ? 300 : 0);
      try {
        return boot.undo(cardRef, runId);
      } catch {
        throw new UiErrorException({ kind: "card_changed", detail: "There is no such run to put back.", stillSafe: "Nothing was changed on your card." });
      }
    },
    async ownFilesStatus(cardRef) {
      await sleep(options.paced ? 300 : delay / 2);
      const found = mockOwnCard(cardRef);
      return own.status(cardRef, found.writable, found.reason === "main");
    },
    async ownFilesPlan(cardRef, replaceDifferent = false) {
      await sleep(options.paced ? 300 : delay / 2);
      const found = mockOwnCard(cardRef);
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: found.label, detail: `${found.label} is the main card, and this app does not change it while it is being tested.`, stillSafe: "Nothing was changed on your card." });
      return own.plan(cardRef, replaceDifferent);
    },
    async ownFilesApply(cardRef, planHash, onProgress) {
      const found = mockOwnCard(cardRef);
      if (!found.writable) throw new UiErrorException({ kind: "protected", subject: found.label });
      const narration = narrate(onProgress);
      const names = [t("ownfiles.work.save"), t("ownfiles.work.write"), t("ownfiles.work.check")];
      for (const [n, message] of names.entries()) {
        narration.emit({ stage: `step-${n}`, message, done: n, total: names.length });
        await sleep(options.paced ? 300 : 0);
      }
      try {
        return own.apply(cardRef, planHash);
      } catch {
        throw new UiErrorException({ kind: "card_changed", detail: "There is no saved plan with that hash.", stillSafe: "Nothing was written to your card." });
      }
    },
    async ownFilesUndo(cardRef, runId, onProgress) {
      const narration = narrate(onProgress);
      narration.emit({ stage: "restore", message: t("ownfiles.undo.working"), done: 0, total: 1 });
      await sleep(options.paced ? 300 : 0);
      try {
        return own.undo(cardRef, runId);
      } catch {
        throw new UiErrorException({ kind: "card_changed", detail: "There is no such run to put back.", stillSafe: "Nothing was changed on your card." });
      }
    },
    async ownFilesSavePlan(cardRef) {
      await sleep(options.paced ? 300 : delay / 2);
      mockOwnCard(cardRef);
      return own.savePlan(cardRef);
    },
    async ownFilesSave(cardRef) {
      await sleep(options.paced ? 300 : delay / 2);
      mockOwnCard(cardRef);
      return own.save(cardRef);
    },
    async careVerify(cardRef) {
      const label = cardRef.replace(/^card:/, "");
      const done = careApplied.get(label);
      if (!done) throw new UiErrorException({ kind: "not_found", detail: "There is no finished update of this card to check." });
      return mockCareApplied(done.plan, done.run).verify;
    },
    async namesDbStatus() {
      await sleep(delay / 4);
      return { ...namesDb };
    },
    async namesDbUpdate(request = {}) {
      if (request.auto && (!namesDb.keepUpToDate || !namesDb.autoCheckDue)) return { result: request.auto && !namesDb.keepUpToDate ? ("not_asked" as const) : ("not_due" as const), changed: false, status: { ...namesDb } };
      await sleep(options.paced ? 1400 : delay);
      if (options.namesOffline) return { result: "offline" as const, changed: false, note: "could not reach raw.githubusercontent.com", status: { ...namesDb, lastAttemptOk: false } };
      const first = namesDb.state === "not_downloaded";
      const now = new Date(MOCK_NOW * 1000).toISOString();
      namesDb = { ...namesDb, state: "ready", entries: namesDb.entries || 29_774, picturesListed: 19_601, updatedAt: first ? now : (namesDb.updatedAt ?? now), checkedAt: now, ageDays: 0, autoCheckDue: false, lastAttemptOk: true };
      return { result: first ? ("downloaded" as const) : ("up_to_date" as const), changed: first, status: { ...namesDb } };
    },
    async namesDbSettings(change) {
      await sleep(delay / 4);
      namesDb = { ...namesDb, ...(change.keepUpToDate !== undefined ? { keepUpToDate: change.keepUpToDate } : {}), ...(change.fetchPictures !== undefined ? { fetchPictures: change.fetchPictures } : {}) };
      return { ...namesDb };
    },
    async namesDbPictures(titleIds) {
      await sleep(delay / 2);
      return namesDb.fetchPictures ? titleIds.length : 0;
    },
    ...storage,
    async emummcGames(cardId) {
      await sleep(delay);
      if (cardId !== "card-switch2") return { applicable: false, readable: false, games: [], recordedOnCard: 0 };
      return { applicable: true, readable: true, firmware: "20.5.0", games: buildSysnandEmummcGames(), recordedOnCard: 18 };
    },
    async keyFile(cardId) {
      return { found: true, source: "card_file" as const, consoleFingerprint: cardId === "card-switch2" ? "4D2B-A07E-91C3-5BF2" : "7F3A-9C21-04D8-B3E6", newestGeneration: "12" };
    },
    async getGame(cardId, gameId): Promise<GameDetail> {
      await sleep(delay / 2);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
      return { ...game, languages: ["English", "Spanish", "French"], ticketCount: game.parts.length };
    },
    async librarySources() {
      return sources.map((s) => ({ ...s }));
    },
    async saveLibrarySources(next: LibrarySource[]) {
      sources = next.map((s) => ({ ...s }));
      return sources.map((s) => ({ ...s }));
    },
    async libraryFolders(): Promise<LibraryFolders> {
      await sleep(delay / 4);
      const shown = libRevealed > 0 || libScanned;
      const lastScan = libScanAt;
      const all = mockFolders(lib.slice(0, libRevealed), shown, lastScan);
      const never = (f: LibraryFolder): LibraryFolder => (unscannedFolders.has(f.label) && f.purpose === "games" && f.enabled ? { ...f, state: "not_scanned", lastScan: null, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } } : f);
      const folders = libFolders.map((edit) => {
        const known = all.find((f) => f.label === originOf(edit.label));
        // A folder added in this session has nothing indexed until the next scan, and it can be reached.
        return known ? { ...known, id: edit.label, label: edit.label, path: edit.path, purpose: edit.purpose, enabled: edit.enabled, priority: edit.priority, state: edit.purpose !== "games" ? ("not_scanned_here" as const) : !edit.enabled ? ("paused" as const) : known.state } : { id: edit.label, label: edit.label, path: edit.path, purpose: edit.purpose, enabled: edit.enabled, priority: edit.priority, state: edit.purpose !== "games" ? ("not_scanned_here" as const) : !edit.enabled ? ("paused" as const) : ("not_scanned" as const), reachable: edit.enabled && edit.purpose === "games" ? true : null, lastScan: null, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } };
      }).map(never).map((f) => withOffline(f, offlineFolders, originOf(f.label), libRevealed > 0 || libScanned, lastScan)).map((f): LibraryFolder => {
        // What the folder manager adds: the size of the files, the drive's free space, the folder's own look-through time and whether it changed since.
        const origin = originOf(f.label);
        const looked = f.purpose === "games" && f.state !== "not_scanned" && f.state !== "not_scanned_here" && f.state !== "unreachable";
        const sizeBytes = looked ? folderRows(lib.slice(0, libRevealed), origin, f.path, false).reduce((sum, r) => sum + r.fileSizeBytes, 0) : 0;
        const drive = f.reachable === false ? undefined : MOCK_DRIVE[origin];
        return { ...f, lastScan: looked ? (folderScanAt.get(origin) ?? f.lastScan) : f.lastScan, sizeBytes, freeBytes: drive?.free ?? null, totalBytes: drive?.total ?? null, changed: looked && f.state === "ready" ? changedFolders.has(origin) : null };
      });
      return { folders, packages: lib.slice(0, libRevealed).reduce((sum, g) => sum + (g.base ? 1 : 0) + (g.update ? 1 : 0) + g.extras.length, 0), lastScan: libRevealed > 0 || libScanned ? lastScan : null };
    },
    async saveLibraryFolders(next: LibraryFolderEdit[]): Promise<LibraryFolders> {
      libFolders = next.map((f) => ({ ...f }));
      return api.libraryFolders();
    },
    async scanLibraryFolders(scanOptions, onProgress): Promise<LibraryScanSummary> {
      cancelled = false;
      const total = lib.length;
      const files = (g: (typeof lib)[number]) => (g.base ? 1 : 0) + (g.update ? 1 : 0) + g.extras.length;
      const allFiles = lib.reduce((sum, g) => sum + files(g), 0);
      // A fresh library (or "look again") fills from the start; a rescan of a full one just confirms it.
      const fresh = scanOptions?.rescan === true || libRevealed === 0;
      if (fresh && options.paced) libRevealed = 0;
      const batch = options.paced ? Math.max(1, Math.ceil(total / 70)) : total;
      let seenFiles = lib.slice(0, libRevealed).reduce((sum, g) => sum + files(g), 0);
      const emit = (from: number, to: number, last: string | undefined) => {
        const slice = lib.slice(from, to);
        const found = lib.slice(0, to).reduce((acc, g) => ({ games: acc.games + (g.base ? 1 : 0), updates: acc.updates + (g.update ? 1 : 0), extras: acc.extras + g.extras.length, damaged: acc.damaged + (g.damaged ? 1 : 0) }), { games: 0, updates: 0, extras: 0, damaged: 0 });
        const discovered = slice.slice(-4).flatMap((g, i) => [{ id: `${g.id}-b${i}`, label: g.name, kind: "game" }, ...(g.update ? [{ id: `${g.id}-u`, label: g.name, kind: "update" }] : [])]);
        narrate(onProgress).emit({ stage: to >= total ? "library:done" : "library:inspecting", message: to >= total ? t("library.scan.finished") : t("library.scan.looking", { name: last ?? "" }), done: seenFiles, total: allFiles, found, discovered });
      };
      let from = libRevealed;
      if (!options.paced) {
        libRevealed = total;
        seenFiles = allFiles;
        emit(0, total, lib[total - 1]?.name);
      } else {
        while (from < total) {
          if (cancelled) break;
          const to = Math.min(total, from + batch);
          seenFiles += lib.slice(from, to).reduce((sum, g) => sum + files(g), 0);
          libRevealed = to;
          emit(from, to, lib[to - 1]?.name);
          from = to;
          await sleep(110);
        }
      }
      libScanned = true;
      // A scan that ran to the end brings every folder up to date (the engine reuses what has not changed); a look through one folder brings only that one.
      if (libRevealed >= total && scanOptions?.folder) {
        const origin = originOf(scanOptions.folder);
        unscannedFolders.delete(scanOptions.folder);
        changedFolders.delete(origin);
        folderScanAt.set(origin, Math.floor(Date.now() / 1000));
      } else if (libRevealed >= total) {
        unscannedFolders.clear();
        changedFolders.clear();
        folderScanAt.clear();
        libScanAt = Math.floor(Date.now() / 1000);
      }
      return { packages: allFiles, inspected: libRevealed, reused: 0, failed: 0, cancelled: libRevealed < total, elapsedMs: 0 };
    },
    async libraryFolderContents(query) {
      await sleep(delay / 4);
      const folder = (await api.libraryFolders()).folders.find((f) => f.label === query.folder && f.purpose === "games");
      if (!folder) throw new UiErrorException({ kind: "not_found", subject: query.folder, detail: query.folder });
      const origin = originOf(folder.label);
      // From what the last look-through saved: a folder never looked through holds nothing yet.
      const rows = folder.state === "not_scanned" ? [] : folderRows(lib.slice(0, libRevealed), origin, folder.path, origin === "Games on my server" && lib.length > 6);
      return answerContents(folder, rows, query);
    },
    async libraryFolderOpen(label) {
      await sleep(delay / 4);
      const folder = (await api.libraryFolders()).folders.find((f) => f.label === label);
      if (!folder) throw new UiErrorException({ kind: "not_found", subject: label, detail: label });
      if (folder.reachable === false) throw new UiErrorException({ kind: "io", subject: label, detail: `${folder.path} does not answer` });
    },
    async libraryFolderRename(label, newLabel) {
      await sleep(delay / 4);
      const next = newLabel.trim();
      if (next === "" || libFolders.some((f) => f.label !== label && f.label.toLowerCase() === next.toLowerCase())) throw new UiErrorException({ kind: "invalid", subject: next, detail: next === "" ? "the name is empty" : "another folder already has this name" });
      if (!libFolders.some((f) => f.label === label)) throw new UiErrorException({ kind: "not_found", subject: label, detail: label });
      libFolders = libFolders.map((f) => (f.label === label ? { ...f, label: next } : f));
      if (next !== label) {
        originalLabel.set(next, originOf(label));
        originalLabel.delete(label);
        if (unscannedFolders.delete(label)) unscannedFolders.add(next);
      }
      return next;
    },
    async libraryList(query) {
      await sleep(delay / 4);
      const held = query.cardId ? (query.cardId === "card-test" ? cardHeld : new Map()) : null;
      const label = query.cardId ? card(query.cardId).label : undefined;
      const active = new Set(libFolders.filter((f) => f.enabled && f.purpose === "games" && !unscannedFolders.has(f.label)).map((f) => originOf(f.label)));
      // The review of the archived games asks for what the card does not hold: the library then also has the files of the card's archived games (the console lists them, the card
      // has none). Only in the default made-up library: a test that sizes the library itself (`libraryGames`) counts exactly its own games.
      const archivedAsk = query.cardId !== undefined && query.filters.length === 1 && query.filters[0] === "not_on_card" && options.libraryGames === undefined;
      const pool = [...lib.slice(0, libRevealed), ...(archivedAsk && libRevealed > 0 ? archivedLib : [])];
      return queryMock(pool, pool.length, query, held, label, active);
    },
    async libraryGame(applicationId, cardId) {
      await sleep(delay / 4);
      const game = lib.find((g) => g.id === applicationId) ?? reinstallLib.find((g) => g.id === applicationId) ?? archivedLib.find((g) => g.id === applicationId);
      if (!game) throw new UiErrorException({ kind: "not_found", detail: applicationId });
      return detailMock(game, cardId === "card-test" ? cardHeld.get(game.id) : undefined, cardId !== undefined);
    },
    async librarySelect(cardId, items: LibrarySelectItem[]) {
      await sleep(delay / 4);
      const held = cardId ? (cardId === "card-test" ? cardHeld : new Map()) : null;
      const picked = selectMock([...lib, ...reinstallLib, ...archivedLib], held, items);
      for (const item of items) {
        const key = selectionKey(item);
        const g = picked.games.find((x) => x.applicationId === item.applicationId);
        const game = [...lib, ...reinstallLib, ...archivedLib].find((x) => x.id === item.applicationId);
        if (!g || !game) {
          libSelections.delete(key);
          continue;
        }
        const what = g.parts.map((p) => (p.kind === "base" ? t("found.brings.game") : p.kind === "update" ? t("found.brings.update") : t("found.brings.extra"))).filter((w, i, all) => all.indexOf(w) === i).join(", ");
        libSelections.set(key, { name: game.name, iconUrl: game.iconUrl, sizeBytes: g.parts.reduce((sum, p) => sum + p.sizeBytes, 0), what, hasBase: g.parts.some((p) => p.kind === "base"), applicationId: game.id, parts: g.parts.map((p) => ({ titleId: p.titleId, sizeBytes: p.sizeBytes })) });
      }
      return picked;
    },
    async libraryIcon(iconPath: string) {
      // The staged games read hands out `mock-icon:<game id>` handles; the picture is the mock game's own.
      const id = iconPath.startsWith("mock-icon:") ? iconPath.slice("mock-icon:".length) : null;
      return id ? [...gamesByCard.values()].flat().find((g) => g.id === id)?.iconUrl : undefined;
    },
    async scanLibrary(cardId, onProgress?: ProgressListener): Promise<FoundGame[]> {
      const installed = new Set(gamesOf(cardId).map((g) => g.name));
      const found: FoundGame[] = [];
      await sleep(delay);
      if (onProgress) await play("scan", libraryBeats(), narrate(onProgress));
      LIBRARY_ONLY.forEach(([name, publisher, gb], i) => {
        if (installed.has(name)) return;
        found.push({ id: `found-${i}`, name, publisher, iconUrl: artwork(name, i + 3), sizeBytes: gb * GB, state: "new", brings: ["The game", i % 2 ? "Update 1.1" : "Extra content"], sourceLabel: "Games on my server" });
      });
      gamesOf(cardId).slice(0, 4).forEach((g, i) => {
        if (g.update) found.push({ id: `found-upd-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: g.update.sizeBytes, state: "update", brings: [`Update ${g.update.toVersion}`], sourceLabel: g.update.sourceLabel });
        else if (i === 2) found.push({ id: `found-ext-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: 0.3 * GB, state: "extra", brings: ["2 extra packs"], sourceLabel: "Games on my server" });
        else found.push({ id: `found-have-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: g.sizeBytes, state: "have", brings: ["Already on this card"], sourceLabel: "Games on my server" });
      });
      found.push({ id: "found-bad", name: "Broken Download", publisher: "Unknown", sizeBytes: 1.2 * GB, state: "problem", brings: [], sourceLabel: "Old downloads", problem: "content_missing" });
      return found;
    },
    async checkSpace(cardId, selection: AddSelection) {
      await sleep(delay / 4);
      const library = await api.scanLibrary(cardId);
      const legacy = library.filter((f) => selection.foundIds.includes(f.id) && f.state !== "problem" && f.state !== "have").map((f) => ({ id: f.id, name: f.name, sizeBytes: f.sizeBytes }));
      const chosen = selection.foundIds.filter(isLibraryKey).flatMap((id) => {
        const entry = libSelections.get(id);
        return entry ? [{ id, name: entry.name, sizeBytes: entry.sizeBytes }] : [];
      });
      return spaceFor(cardId, selection.storage, [...legacy, ...chosen]);
    },
    async planAdd(cardId, selection: AddSelection) {
      await sleep(delay / 2);
      protect(cardId);
      const library = await api.scanLibrary(cardId);
      const chosen = library.filter((f) => selection.foundIds.includes(f.id));
      const fromLibrary = selection.foundIds.filter(isLibraryKey).flatMap((id) => {
        const entry = libSelections.get(id);
        return entry ? [{ id, ...entry }] : [];
      });
      const items: PlanItem[] = [...chosen.map((f) => ({ gameName: f.name, iconUrl: f.iconUrl, what: f.brings.join(", "), sizeBytes: f.sizeBytes })), ...fromLibrary.map((l) => ({ gameName: l.name, iconUrl: l.iconUrl, what: l.what, sizeBytes: l.sizeBytes }))];
      const added = items.reduce((s, i) => s + i.sizeBytes, 0);
      const space = spaceFor(cardId, selection.storage, [...chosen.filter((f) => f.state !== "problem").map((f) => ({ id: f.id, name: f.name, sizeBytes: f.sizeBytes })), ...fromLibrary.map((l) => ({ id: l.id, name: l.name, sizeBytes: l.sizeBytes }))]);
      /** What an install again brought back, so Undo can put the entries back as they were. */
      const restored: Array<{ game: Game; part: GamePart; size: number; gameWasArchived: boolean; partWasArchived: boolean }> = [];
      const plan = makePlan(cardId, "add", items, added, 0, () => {
        const list = gamesOf(cardId);
        chosen.forEach((f) => {
          if (f.state === "new") {
            list.unshift({ id: nextId("g"), name: f.name, publisher: f.publisher, displayVersion: "1.0.0", iconUrl: f.iconUrl, sizeBytes: f.sizeBytes, storage: selection.storage, parts: [], extraMissing: 0, problems: [] });
          }
        });
        fromLibrary.forEach((l) => {
          const there = list.find((g) => g.id === l.applicationId);
          if (there) {
            // An install again: the parts the console kept an entry for get their files back (an archived game gets its game back).
            const back = new Set(l.parts.map((p) => p.titleId));
            const wasArchived = there.archived === true;
            for (const p of there.parts) {
              const size = l.parts.find((x) => x.titleId === p.titleId)?.sizeBytes;
              // A whole archived game has no files for any of its parts: each part the folders bring back gets its files (and the game is no longer archived).
              if (back.has(p.titleId) && (p.archived || wasArchived) && size !== undefined) {
                restored.push({ game: there, part: p, size, gameWasArchived: wasArchived, partWasArchived: p.archived === true });
                p.archived = undefined;
                p.sizeBytes = size;
                there.sizeBytes += size;
              }
            }
            if (there.archived) there.archived = undefined;
            return;
          }
          if (l.hasBase) list.unshift({ id: nextId("g"), name: l.name, publisher: "", displayVersion: "1.0.0", iconUrl: l.iconUrl, sizeBytes: l.sizeBytes, storage: selection.storage, parts: [], extraMissing: 0, problems: [] });
        });
      }, {}, () => {
        for (const r of restored) {
          if (r.partWasArchived) r.part.archived = true;
          r.part.sizeBytes = 0;
          r.game.sizeBytes -= r.size;
          if (r.gameWasArchived) r.game.archived = true;
        }
      });
      plan.space = space;
      chosen.forEach((f) => {
        if (f.state === "problem") plan.refusals.push({ code: "missing_content", gameName: f.name });
        if (f.state === "extra") plan.warnings.push({ code: "needs_newer_system", gameName: f.name });
      });
      return plan;
    },
    async planUpdates(cardId, exclude = [], options = {}) {
      await sleep(delay / 2);
      protect(cardId);
      requireCanChange(cardId);
      await play("updates:check", updateBeats(), narrate());
      const all = gamesOf(cardId).filter((g) => g.update && (!options.only || options.only.includes(g.id)));
      const big = new Set(options.skipOverBytes ? all.filter((g) => (g.update?.sizeBytes ?? 0) > (options.skipOverBytes ?? 0)).map((g) => g.id) : []);
      const wanted = all.filter((g) => !exclude.includes(g.id) && !big.has(g.id));
      // Like the engine: updates are taken in order while the card has room; the ones that no longer fit are left out and counted, with the room they need.
      let room = leaveOutNoRoom ? card(cardId).freeBytes : null;
      const noRoom: typeof wanted = [];
      const games = wanted.filter((g) => {
        const size = g.update?.sizeBytes ?? 0;
        if (room !== null && size > room) {
          noRoom.push(g);
          return false;
        }
        if (room !== null) room -= size;
        return true;
      });
      const items: PlanItem[] = games.map((g) => ({ gameName: g.name, iconUrl: g.iconUrl, what: `Update ${g.update?.toVersion}`, sizeBytes: g.update?.sizeBytes ?? 0 }));
      const added = items.reduce((s, i) => s + i.sizeBytes, 0);
      const space = spaceFor(cardId, "card", games.map((g) => ({ id: g.id, name: g.name, sizeBytes: g.update?.sizeBytes ?? 0 })));
      const plan = makePlan(cardId, "update", items, added, 0, () => {
        games.forEach((g) => {
          g.displayVersion = g.update?.toVersion ?? g.displayVersion;
          g.update = undefined;
        });
      }, { space });
      return { plan, offers: all.map((g) => ({ gameId: g.id, what: `Update ${g.update?.toVersion}` })), skippedBig: big.size, skippedNoSpace: { count: noRoom.length, bytes: noRoom.reduce((sum, g) => sum + (g.update?.sizeBytes ?? 0), 0) } };
    },
    async planRemove(cardId, gameId, parts) {
      return api.planRemoveMany(cardId, [{ gameId, parts }], { exportFirst: false });
    },
    async planRemoveMany(cardId, requested: RemoveItem[], opts: RemoveOptions) {
      await sleep(delay / 2);
      protect(cardId);
      requireCanChange(cardId);
      // Like the engine: one line per record taken out (each extra is its own line), or one line for a whole game.
      const lines = requested.flatMap((r) => {
        const game = gamesOf(cardId).find((g) => g.id === r.gameId);
        if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
        if (r.parts === "everything") return [{ game, part: null as GamePart | null, entryOnly: false, size: game.archived ? 0 : game.sizeBytes, what: t(game.archived ? "plan.what.leftover" : "plan.what.everything"), partKind: undefined as "extra" | "update" | undefined }];
        const kind = r.parts === "update" || r.parts === "archivedUpdate" ? "update" : "extra";
        const leftoverOnly = r.parts === "archivedUpdate" || r.parts === "archivedExtras";
        const wanted = r.titleIds ? new Set(r.titleIds.map((id) => id.toLowerCase())) : null;
        const extras = game.parts.filter((p) => p.kind === "extra");
        return game.parts
          .filter((p) => p.kind === kind && (!leftoverOnly || p.archived === true) && (!wanted || wanted.has(p.titleId.toLowerCase())))
          .map((part) => {
            // An archived part has no files: only the console's leftover entry goes.
            const entryOnly = leftoverOnly || (wanted !== null && part.archived === true);
            const what = entryOnly ? t("plan.what.leftoverPart") : kind === "update" ? t("plan.what.update") : wanted ? extraLine(part, extras.indexOf(part) + 1) : t("plan.what.extra");
            return { game, part, entryOnly, size: part.sizeBytes, what, partKind: kind as "extra" | "update" | undefined };
          });
      });
      const total = lines.reduce((sum, l) => sum + l.size, 0);
      // An archived game has no files, so there is nothing to copy first.
      const exporting = opts.exportFirst && Boolean(opts.exportDir) && !lines.every((l) => l.game.archived);
      const exportFree = options.exportFreeBytes ?? 500 * GB;
      const plan = makePlan(cardId, "remove", lines.map((l) => ({ gameName: l.game.name, iconUrl: l.game.iconUrl, what: l.what, sizeBytes: l.size })), 0, total, () => {
        for (const l of lines) {
          if (l.entryOnly) continue; // held back: not proven on a console yet
          if (l.part === null) gamesByCard.set(cardId, gamesOf(cardId).filter((g) => g.id !== l.game.id));
          else {
            const gone = l.part;
            l.game.parts = l.game.parts.filter((p) => p !== gone);
          }
        }
      });
      plan.freeAfterBytes = -1;
      plan.removal = {
        games: lines.map((l) => ({ name: l.game.name, iconUrl: l.game.iconUrl, what: l.what, sizeBytes: l.size, freesBytes: l.size, ...(l.game.archived || l.entryOnly ? { archived: true } : {}), ...(l.partKind && l.part ? { partKind: l.partKind } : {}) })),
        export: exporting ? { planned: true, dir: opts.exportDir, neededBytes: total, freeBytes: exportFree, overByBytes: Math.max(0, total - exportFree), fits: total <= exportFree } : undefined,
      };
      if (plan.removal.export && !plan.removal.export.fits) plan.refusals.push({ code: "export_no_space" });
      // Like the engine: removing only an archived update or extra is not proven on a console yet.
      for (const name of new Set(lines.filter((l) => l.entryOnly && l.part !== null).map((l) => l.game.name))) plan.refusals.push({ code: "unproven", gameName: name });
      exportDirs.set(plan.id, exporting ? [...new Set(lines.map((l) => l.game.name))].map((name) => `${opts.exportDir}/${name}`) : []);
      return plan;
    },
    async planMove(cardId, gameId, to: StorageKind) {
      await sleep(delay / 2);
      protect(cardId);
      requireCanChange(cardId);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
      if (game.storage === to) {
        const plan = makePlan(cardId, "move", [{ gameName: game.name, iconUrl: game.iconUrl, what: t(to === "card" ? "drawer.action.moveToCard" : "drawer.action.moveToConsole"), sizeBytes: game.sizeBytes }], 0, 0, () => undefined, { steps: moveSteps(to) });
        plan.refusals.push({ code: "already_there", gameName: game.name });
        return plan;
      }
      return makePlan(cardId, "move", [{ gameName: game.name, iconUrl: game.iconUrl, what: t(to === "card" ? "drawer.action.moveToCard" : "drawer.action.moveToConsole"), sizeBytes: game.sizeBytes }], 0, 0, () => {
        game.storage = to;
      }, { warnings: [{ code: "space_unchecked", gameName: game.name }], steps: moveSteps(to) });
    },
    async planMoveRepair(cardId, gameId): Promise<RepairPlan> {
      await sleep(delay / 2);
      protect(cardId);
      requireCanChange(cardId);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "not_found", detail: "not found" });
      const recordedOn: StorageKind = game.storage === "card" ? "card" : "console";
      const make = (id: string, endsOn: StorageKind, finishes: boolean): RepairChoice => ({
        id,
        endsOn,
        finishes,
        engineSummary: finishes ? "Copies the missing files, then removes the old copy." : "Removes the extra copy after checking the one that stays.",
        plan: makePlan(cardId, "move", [{ gameName: game.name, iconUrl: game.iconUrl, what: t(`repair.choice.${id}` as StringKey), sizeBytes: finishes ? game.sizeBytes : 0 }], 0, 0, () => {
          game.storage = endsOn;
          repaired.add(game.id);
        }, { steps: finishes ? moveSteps(endsOn) : [t("repair.step.keep"), t("move.step.permission"), t("move.step.tidy"), t("move.step.check")] }),
      });
      return {
        gameId: game.id,
        gameName: game.name,
        iconUrl: game.iconUrl,
        recordedOn,
        evidence: ["Files of this game are on both storages."],
        choices: recordedOn === "console" ? [make("keep-on-console", "console", false), make("finish-move-to-card", "card", true)] : [make("keep-on-card", "card", false), make("finish-move-to-console", "console", true)],
      };
    },
    async runPlan(cardId, planId, onProgress): Promise<RunResult> {
      cancelled = false;
      const entry = plans.get(planId);
      if (!entry) throw new UiErrorException({ kind: "unknown", detail: "plan expired" });
      protect(cardId);
      if (entry.plan.refusals.length > 0) throw new UiErrorException({ kind: "damaged", detail: "plan has refusals" });
      const steps = ["Checking your memory card", "Preparing the change", "Copying your games", "Checking everything", "Saving an undo"];
      for (let i = 0; i < steps.length; i += 1) {
        if (cancelled) throw new UiErrorException({ kind: "cancelled" });
        onProgress?.({ stage: `step-${i}`, message: steps[i], done: i, total: steps.length });
        // In the browser preview each step lasts long enough to look at (the real engine sends the same numbered steps and no byte counts for a game change).
        await sleep(options.paced ? 1800 : delay);
        if (failNext && i === 2) {
          const kind = failNext;
          failNext = undefined;
          throw new UiErrorException({ kind, subject: card(cardId).label, detail: `mock ${kind}` });
        }
      }
      entry.apply();
      onProgress?.({ stage: "done", message: "All done", done: steps.length, total: steps.length });
      plans.delete(planId);
      // A finished removal or move has no undo (going back from a move is moving the game back).
      if (entry.plan.kind === "remove") return { summary: t("run.done"), removed: [...new Set(entry.plan.items.map((i) => i.gameName))], copies: exportDirs.get(planId)?.length ? exportDirs.get(planId) : undefined };
      if (entry.plan.kind === "move") return { summary: entry.plan.items[0] && repaired.has(gamesOf(cardId).find((g) => g.name === entry.plan.items[0].gameName)?.id ?? "") ? t("repair.done", { name: entry.plan.items[0].gameName }) : t("run.done") };
      const undo: UndoEntry = { id: nextId("undo"), createdAt: MOCK_NOW, description: t("undo.entry.add", { games: entry.plan.items.map((i) => i.gameName).join(", ") }), sizeBytes: entry.plan.bytesAdded + entry.plan.bytesFreed, canUndo: true, status: "ready" };
      if (entry.revert) reverts.set(undo.id, entry.revert);
      undoByCard.set(cardId, [undo, ...(undoByCard.get(cardId) ?? [])]);
      return { undoId: undo.id, summary: t("run.done") };
    },
    async cancel() {
      cancelled = true;
    },
    async checkGames(cardId, only, onProgress) {
      await sleep(delay / 2);
      const found = card(cardId);
      const check = buildMockGamesCheck(found.label, gamesOf(cardId), options.gamesCheck ?? "mixed", only);
      const narration = narrate(onProgress);
      const stepMs = options.gamesCheckStepMs ?? (options.paced ? 160 : 0);
      cancelled = false;
      for (const event of mockCheckEvents(check, options.paced || stepMs > 0 ? 4 : 1)) {
        // The real adapter turns the engine's byte counts into the numbers the progress panel reads; the mock does the same.
        narration.emit(withCheckBytes(event));
        await sleep(stepMs);
        if (cancelled) throw new UiErrorException({ kind: "cancelled", detail: "The check was stopped.", stillSafe: "Nothing was changed." });
      }
      return { ...check, checkedAt: new Date().toISOString() };
    },
    async spaceReport(cardId): Promise<SpaceReport> {
      await sleep(delay / 2);
      const c = card(cardId);
      await play("space:read", cardBeats(), narrate());
      const games = gamesOf(cardId);
      const slices = games.map((g) => ({ gameId: g.id, name: g.name, sizeBytes: g.sizeBytes, storage: g.storage, lastPlayed: g.lastPlayed })).sort((a, b) => b.sizeBytes - a.sizeBytes);
      // Games in the console's own storage: the space map is shown, and nothing is offered to remove (the engine suggests nothing for them).
      if (!capabilityOf(cardId).canChange) return { totalBytes: c.sizeBytes, freeBytes: c.freeBytes ?? 0, slices, leftovers: [], advice: [] };
      const big = slices.filter((s) => s.sizeBytes > 3 * GB && (!s.lastPlayed || MOCK_NOW - s.lastPlayed > 90 * 86400)).slice(0, 3);
      return {
        totalBytes: c.sizeBytes,
        freeBytes: c.freeBytes ?? 0,
        slices,
        // The same numbers the health report carries: 6 empty folders found (4 on the console storage are removed by the clean-up, 2 on the memory card stay), 2 folder markers.
        leftovers: [
          { id: "lo1", kind: "unused_content", sizeBytes: 0.9 * GB, count: 3 },
          ...((tidy ? 4 : 0) + fixes.cardFolders() > 0 ? [{ id: "lo2", kind: "empty_folders" as const, sizeBytes: 0, count: (tidy ? 4 : 0) + fixes.cardFolders(), removable: tidy ? 4 : 0, removableOnCard: fixes.cardFolders(), fixId: tidy ? "fix-folders" : undefined }] : []),
        ],
        advice: big.length ? [{ id: "ad1", kind: "big_unplayed", gameIds: big.map((b) => b.gameId), savesBytes: big.reduce((s, b) => s + b.sizeBytes, 0) }, { id: "ad2", kind: "leftovers", gameIds: [], savesBytes: 0.9 * GB }, ...(tidy ? [{ id: "ad3", kind: "folders" as const, gameIds: [], savesBytes: 0, folders: 4, markers: 2, fixId: "fix-folders" }] : [])] : [{ id: "ad2", kind: "leftovers", gameIds: [], savesBytes: 0.9 * GB }, ...(tidy ? [{ id: "ad3", kind: "folders" as const, gameIds: [], savesBytes: 0, folders: 4, markers: 2, fixId: "fix-folders" }] : [])],
      };
    },
    async cardHealth(cardId): Promise<HealthReport> {
      await sleep(delay / 2);
      const c = card(cardId);
      await play("health:read", cardBeats(), narrate());
      if (cardId === "card-switch2") return buildSysnandHealth();
      if (!c.writable) {
        return {
          overall: "good",
          notChecked: [],
          findings: [
            { id: "p1", code: "protected_card", severity: "info", title: "This card is protected", whatHappened: "This is your main card, so we only look.", stillSafe: "Nothing was changed.", whatToDo: "Pick your test card to make changes." },
            { id: "p2", code: "files_verified", severity: "ok", title: "Your files are all in the right places", whatHappened: "We read the files and they all look right.", stillSafe: "Your games were not changed.", whatToDo: "Nothing to do." },
          ],
        };
      }
      const report = buildHealth();
      // One game with a move left half done, so the repair screen can be looked at (and cleared once repaired).
      const stuck = gamesOf(cardId).find((g) => g.name === "Garden Friends");
      if (stuck && !repaired.has(stuck.id)) {
        report.findings.push({ id: "f5", code: "half_moved_game", severity: "problem", repairGameIds: [stuck.id], title: "A game move was left half done", whatHappened: "1 game is stored in two places at once, probably because a move was interrupted.", stillSafe: "Your save data and the game files that are still in their original place were not touched.", whatToDo: "Pick where the game should end up." });
      }
      if (options.healthNotHashed) report.unchecked = [{ id: "not_hashed:0", code: "not_hashed", title: "Whether a game file is damaged", whatHappened: "The app looked at your games, but it did not read every file to see whether one is damaged.", stillSafe: "Nothing is known to be wrong, and nothing was changed.", whatToDo: "Press Check my games to read every game file. It takes a few minutes and changes nothing." }];
      if (!tidy) report.findings = report.findings.filter((f) => !f.fixId);
      // The memory card's empty folders, the old signature patches and the archived games' leftover entries, as the card is now.
      fixes.decorate(report, { consoleTidy: tidy, games: gamesOf(cardId) });
      return report;
    },
    async clonePlan(request, onProgress): Promise<ClonePlan> {
      await sleep(delay);
      await play("clone-scan", cardBeats(), narrate(onProgress));
      try {
        const plan = mapClonePlan(mockClonePlan(toRustCloneRequest(request), cards));
        return plan;
      } catch (raw) {
        if (raw instanceof MockCloneRefusal) throw new UiErrorException(mapCloneError({ code: raw.code, message: raw.message }));
        throw raw;
      }
    },
    async firmwareStatus(cardId) {
      card(cardId);
      return { installed: "23.5.0" };
    },
    async planFirmware() {
      return { filesToAdd: 12, bytesToAdd: 480 * MB, filesToRemove: 3, problems: [] };
    },
    async planFix(cardId) {
      await sleep(delay / 2);
      protect(cardId);
      requireCanChange(cardId);
      const items: PlanItem[] = tidy ? [{ gameName: t("fix.item.archive_bits"), what: t("fix.what.count", { count: 2 }), sizeBytes: 0 }, { gameName: t("fix.item.empty_folders"), what: t("fix.what.count", { count: 4 }), sizeBytes: 0 }] : [];
      return makePlan(cardId, "fix", items, 0, 0, () => {
        tidy = false;
      }, { changesCard: tidy, freeAfterBytes: card(cardId).freeBytes ?? 0 }, () => {
        tidy = true;
      });
    },
    async listQueue() {
      return queue.map((q) => ({ ...q }));
    },
    async runQueue(onProgress): Promise<QueueOutcome> {
      onProgress?.({ stage: "queue", message: t("queue.running"), done: 0, total: 1 });
      await sleep(delay);
      queue = queue.map((q) => (q.state === "done" ? q : { ...q, state: "done", note: undefined, attempts: q.attempts + 1 }));
      onProgress?.({ stage: "queue", message: t("queue.running"), done: 1, total: 1 });
      return { summary: t("queue.done"), attention: 0 };
    },
    async clearQueue() {
      const before = queue.length;
      queue = queue.filter((q) => q.state !== "done");
      return before - queue.length;
    },
    async listUndo(cardId) {
      return (undoByCard.get(cardId) ?? []).map((u) => ({ ...u }));
    },
    async undo(cardId, undoId): Promise<RunResult> {
      protect(cardId);
      await sleep(delay);
      reverts.get(undoId)?.();
      undoByCard.set(cardId, (undoByCard.get(cardId) ?? []).map((u) => (u.id === undoId ? { ...u, canUndo: false, status: "undone" as const } : u)));
      return { summary: "Put back the way it was." };
    },
    async helperStatus() {
      return { platformSupported: true, installed: helperInstalled, setupCommand: helperInstalled ? undefined : "sudo switch-sd-mgr helper-install" };
    },
    async appVersion() {
      return "7.0.0";
    },
    async checkAppUpdate(): Promise<AppUpdateInfo> {
      await sleep(delay);
      const base: AppUpdateInfo = { state: "current", currentVersion: "7.0.0", newer: false, hasChecksums: true, install: { kind: "portable", canUpdateItself: true } };
      const merged = { ...base, ...(options.appUpdate ?? {}) };
      return { ...merged, state: merged.state === "unavailable" ? "unavailable" : merged.newer ? "available" : "current" };
    },
    async applyAppUpdate(latest, onProgress): Promise<AppUpdateResult> {
      onProgress?.({ stage: "download", message: t("settings.updates.progress"), done: 1, total: 2 });
      await sleep(delay);
      return { updated: true, from: "7.0.0", to: latest, restartRequired: true };
    },
    subscribeAppUpdate(listener) {
      updateListeners.add(listener);
      return () => {
        updateListeners.delete(listener);
      };
    },
    subscribeProgress(listener) {
      progressListeners.add(listener);
      return () => {
        progressListeners.delete(listener);
      };
    },
    subscribeCards(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
  // The start-up check finding a newer version (the quiet "Update available" notice).
  if (options.appUpdate?.newer) void sleep(delay * 2).then(() => api.checkAppUpdate().then((info) => updateListeners.forEach((l) => l(info))));
  return api;
}
