// ./src/api/realApi.ts
/**
 * Engine adapter over the Tauri commands in src-tauri/src/commands/games.rs (docs/API_SURFACE.md). It
 * composes the granular Rust steps (plan, build a delta, apply it, finish) into the UI's plan/run model,
 * translates shapes with realMap.ts and errors with errors.ts. Used inside the Tauri app; the mock engine
 * (mockApi.ts) is used in the browser and in tests (see shouldUseMock in gamesApi.ts).
 *
 * Mapping (UI call -> Rust):
 *   listCards            -> cmd_games_cards (polled every 5 s for plug/unplug)
 *   listGames            -> cmd_games_installed { target } + cmd_games_icon { path } for each picture (the parts of each game, with
 *                           their names and where the names came from, are the engine's `parts`; the Game names database is always used
 *                           when this computer has it, and the card's own names win)
 *   namesDbStatus/Update/Settings/Pictures -> cmd_names_db_status / cmd_names_db_update { request: { auto } } / cmd_names_db_settings
 *                           { change } / cmd_names_db_pictures { request: { title_ids } } (the network only with update and pictures)
 *   emummcGames          -> cmd_games_emummc_games { target } (a SysNAND card's emuMMC games, read only)
 *   keyFile              -> cmd_keys_status (where the key file came from and the console code; never a key)
 *   getGame              -> cmd_games_title_detail { target, titleId }
 *   librarySources/save  -> cmd_games_library_config / cmd_games_library_set_config
 *   scanLibrary          -> cmd_keys_status, cmd_games_library_scan { keys, request }, cmd_games_library_plan
 *   planAdd/planUpdates  -> cmd_games_install_plan { target, packages, options }
 *   planRemove           -> the bulk commands below with one item (there is no single-game uninstall plan call)
 *   planMove             -> cmd_games_move_plan { target, titleId, to }
 *   runPlan (add, remove)-> cmd_games_*_build (confirm = plan_hash) -> cmd_games_delta_apply (confirm = delta_id)
 *                           -> cmd_games_delta_verify (the "checked afterwards" step)
 *   runPlan (move)       -> cmd_games_move_build -> cmd_games_delta_apply -> cmd_games_move_finish
 *   planFix / runPlan    -> cmd_games_fix_plan -> cmd_games_fix_build (confirm = plan_hash) -> cmd_games_delta_apply (no finish step)
 *   spaceReport/cardHealth -> cmd_games_card_health (one cached report serves both screens)
 *   checkGames           -> cmd_games_check { target, only? } (read only, minutes; stage `check` streams BYTES as done/total, found.games_done/games_total)
 *   firmwareStatus/Plan  -> cmd_games_firmware_status / cmd_games_firmware_plan
 *   clonePlan            -> cmd_games_clone_plan { request } (read-only; the engine finds the keys; progress on games://progress)
 *   listUndo/undo        -> cmd_games_undo_files, cmd_games_delta_verify, cmd_games_undo (installs and fixes only: a finished move or
 *                           removal has no undo; going back from a move is moving the game back)
 *   planRemoveMany/runPlan -> cmd_games_uninstall_bulk_plan -> cmd_games_uninstall_bulk_build (confirm = plan_hash, ONE delta,
 *                           optional NSP copies first) -> cmd_games_delta_apply -> cmd_games_uninstall_finish (confirm = a title id)
 *   checkSpace           -> cmd_games_install_plan { space, deselect_to_fit }
 *   listQueue/runQueue   -> cmd_queue_list / cmd_queue_run { apply, confirmed } / cmd_queue_clear
 *   helperStatus, cancel -> cmd_games_helper_status, cmd_games_cancel
 *   emummcBackups        -> cmd_emummc_backups { card } (the images to choose from; nothing is read from them)
 *   emummcRestorePlan    -> cmd_emummc_restore { card, image, dry_run: true } (read-only, minutes; bytes compared on the progress event)
 *   emummcRestoreApply   -> cmd_emummc_restore { card, image, confirm = plan_hash, confirm_name, acknowledge_replace } (safety copy first, read back; its undo is `undo` on the undo file)
 *   emummcBackupPlan     -> cmd_emummc_backup_plan { card } (read-only: kind, size, folder, free space, time)
 *   emummcBackup         -> cmd_emummc_backup { card, reason, confirm = plan_hash } (reads the card, writes on this computer only; stages backup_copy, backup_verify)
 *   emummcBackupVerify   -> cmd_emummc_backup_verify { image } (reads it again; writes only the record)
 *   emummcBackupRecord   -> cmd_emummc_backup_record { image } (the record of a backup that has none)
 * Progress arrives on the event `games://progress`.
 *
 * Not provided by Rust: per-game play statistics other than the health space map; adding to the queue from this app.
 */
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { mapCloneError, mapRustError, mapStorageError, mapUpdateError } from "./errors";
import { mapStorageOutcome, mapStoragePlan, mapStorageSettings, mapStorageStatus } from "./storageMap";
import type { RustStorageOutcome, RustStoragePlan, RustStorageSettings, RustStorageStatus } from "./storageMap";
import { mapClonePlan, toRustCloneRequest } from "./cloneMap";
import type { RustClonePlan } from "./cloneMap";
import type { BootApplyView, BootMenuStatus, BootPlan, BootUndoView } from "./bootTypes";
import type { OwnApplyView, OwnFilesView, OwnSaveView } from "./ownTypes";
import type { CareApplyView, CareCardsView, CareLeaveAloneView, CarePlan, CareRuns, CareStatusView, CareUndoView, CareVerifyView, IconView } from "./careTypes";
import type { EmummcBackup, EmummcBackupPlan, EmummcBackupRecord, EmummcBackupVerify, EmummcBackups, EmummcRestore } from "./backupTypes";
import type { AddSelection, GamesApi, ProgressListener } from "./gamesApi";
import { UiErrorException } from "./gamesApi";
import { extraLine } from "./partLabel";
import { isLibraryKey, selectionKey } from "./libraryKeys";
import { mapDetail, mapFolders, mapList, mapScanEvent, mapScanSummary, mapSelection } from "./libraryMap";
import { createRealFolderApi } from "./realFolders";
import { mapGamesCheck, withCheckBytes } from "./checkMap";
import type { RustGamesCheck } from "./checkMap";
import type { RustDetail, RustFolder, RustList, RustProgress, RustSelection } from "./libraryMap";
import {
  mapSpace,
  mapApp,
  mapCard,
  mapCardGames,
  mapNamesDb,
  mapNamesDbUpdate,
  mapFirmwarePlan,
  mapBulkUninstall,
  mapFixPlan,
  mapHealth,
  mapInstallPlan,
  mapInstalled,
  mapMovePlan,
  mapQueue,
  mapRepair,
  mapSpaceReport,
  releaseNumber,
  targetOf,
  undoEntryOf,
} from "./realMap";
import type { RustRepairView, RustApp, RustBulkUninstallView, RustCard, RustFirmwarePlan, RustFixPlanView, RustHealth, RustInstallPlanView, RustInstalled, RustMeta, RustMovePlanView, RustNamesDb, RustEmummcGames, RustQueueView, RustUndoFile } from "./realMap";
import type {
  AppUpdateInfo,
  AppUpdateResult,
  InstallKind,
  RepairPlan,
  CardGames,
  CardInfo,
  ClonePlan,
  Discovery,
  GamesCheck,
  FoundGame,
  Game,
  GameDetail,
  HealthReport,
  HelperStatus,
  JobProgress,
  LibraryFolderEdit,
  LibraryGameDetail,
  LibraryList,
  LibraryQuery,
  LibraryScanSummary,
  LibrarySelectItem,
  LibrarySelection,
  LibrarySource,
  NamesDb,
  NamesDbUpdate,
  EmummcGames,
  KeyFile,
  Plan,
  PlanRefusal,
  QueueEntry,
  SpaceCheck,
  QueueOutcome,
  RunResult,
  SpaceReport,
  StorageKind,
  UndoEntry,
  UpdateOffer,
} from "./types";

export { mapRustError } from "./errors";
export { mapCard, mapInstalled, mapWarning } from "./realMap";

const PROGRESS_EVENT = "games://progress";
const HEALTH_TTL_MS = 30_000;
const JOURNAL_KEY = "ssm.undoJournal";

/** The version of this app, or an empty string when the platform cannot tell. */
async function appVersion(): Promise<string> {
  try {
    return await getVersion();
  } catch {
    return "";
  }
}

const UPDATE_EVENT = "app://update-available";
const UPDATE_PROGRESS_EVENT = "app://update-progress";

interface RustUpdateInfo {
  current?: string;
  latest?: string;
  newer?: boolean;
  notes?: string | null;
  published_at?: string | null;
  asset?: string | null;
  has_checksums?: boolean;
  releases_url?: string | null;
  install?: { kind?: string; can_update_itself?: boolean; reason?: string | null; what_to_do?: string | null };
}

const INSTALL_KINDS: InstallKind[] = ["portable", "package", "read_only", "unsupported_platform"];

/** `UpdateInfo` of the engine (docs/API_SURFACE.md, "Updating the program") as the Settings screen needs it. */
export function mapAppUpdate(raw: RustUpdateInfo | null | undefined): AppUpdateInfo {
  const r = raw ?? {};
  const kind = INSTALL_KINDS.find((k) => k === r.install?.kind) ?? "portable";
  const newer = r.newer === true;
  return {
    state: newer ? "available" : "current",
    currentVersion: r.current ?? "",
    latestVersion: r.latest ?? undefined,
    newer,
    notes: r.notes ?? undefined,
    publishedAt: r.published_at ?? undefined,
    releasesUrl: r.releases_url ?? undefined,
    asset: r.asset ?? undefined,
    hasChecksums: r.has_checksums !== false,
    install: { kind, canUpdateItself: r.install?.can_update_itself !== false && kind === "portable", reason: r.install?.reason ?? undefined, whatToDo: r.install?.what_to_do ?? undefined },
  };
}

/** True when the engine has no such command (an older build), as opposed to a check that failed. */
const commandMissing = (raw: unknown): boolean => /not found|unknown command|not allowed/i.test(typeof raw === "string" ? raw : raw instanceof Error ? raw.message : JSON.stringify(raw ?? ""));

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (raw) {
    throw new UiErrorException(mapRustError(raw));
  }
}

/** A storage command: its failures are said in the storage sentences (a list that no longer matches the folder, a folder that could not be written). */
async function storageCall<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (raw) {
    throw new UiErrorException(mapStorageError(raw));
  }
}

const toRustStorage = (request: { item: string; olderThanDays?: number; keep?: number }) => ({ item: request.item, ...(request.olderThanDays !== undefined ? { older_than_days: request.olderThanDays } : {}), ...(request.keep !== undefined ? { keep: request.keep } : {}) });

const fail = (kind: UiErrorException["error"]["kind"], detail?: string, hint?: string): never => {
  throw new UiErrorException({ kind, detail, hint });
};

interface ProgressPayload {
  stage: string;
  message: string;
  done?: number | null;
  total?: number | null;
  /** Running counts (absolute) and the things found since the last event, for the loading scenes (see `JobProgress`). */
  found?: Record<string, number> | null;
  discovered?: Array<{ id: string; label: string; kind?: string | null; result?: string | null; data?: Record<string, unknown> | null }> | null;
}

/** What the engine found while it worked, in the shapes the loading scenes take (nothing when the engine said nothing). */
function foundOf(p: ProgressPayload): Pick<JobProgress, "found" | "discovered"> {
  const discovered = (p.discovered ?? []).map((d): Discovery => ({ id: d.id, label: d.label, kind: d.kind ?? undefined, result: d.result === "current" || d.result === "update" || d.result === "missing" ? d.result : undefined, data: d.data ?? undefined }));
  return { found: p.found ?? undefined, discovered: discovered.length > 0 ? discovered : undefined };
}

type Step = (index: number, total: number, message: string) => void;

/**
 * Runs `run` while forwarding the engine's progress sentences. `step` announces the adapter's own stage
 * (the person sees "Step 2 of 4" style progress); engine messages that arrive meanwhile keep the stage's bar.
 */
async function withProgress<T>(onProgress: ProgressListener | undefined, run: (step: Step) => Promise<T>): Promise<T> {
  let current = { done: 0, total: 0 };
  const emit = (stage: string, message: string, done?: number, total?: number, extra?: Pick<JobProgress, "found" | "discovered">) => onProgress?.({ stage, message, done, total, ...extra } satisfies JobProgress);
  const step: Step = (index, total, message) => {
    current = { done: index, total };
    emit(`step-${index}`, message, index, total);
  };
  if (!onProgress) return run(step);
  const stop = await listen<ProgressPayload>(PROGRESS_EVENT, (event) => {
    const p = event.payload;
    if (p.done != null && p.total != null && current.total === 0) emit(p.stage, p.message, p.done, p.total, foundOf(p));
    else emit(p.stage, p.message, current.done, current.total || undefined, foundOf(p));
  });
  try {
    return await run(step);
  } finally {
    stop();
  }
}

// ---- the person's undo journal (names the engine does not know; kept on this computer) ----------

interface JournalEntry {
  id: string;
  cardId: string;
  at: number;
  description: string;
  sizeBytes: number;
  /** Engine undo files in the order the deltas were applied (undone in reverse). */
  undoFiles?: string[];
  done?: boolean;
  /** Bookkeeping files (the undo of an undo): never listed. */
  hidden?: boolean;
}

function readJournal(): JournalEntry[] {
  try {
    const parsed = JSON.parse(window.localStorage.getItem(JOURNAL_KEY) ?? "[]") as JournalEntry[];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function writeJournal(entries: JournalEntry[]) {
  try {
    window.localStorage.setItem(JOURNAL_KEY, JSON.stringify(entries.slice(0, 100)));
  } catch {
    /* not remembered: the engine's own undo files are still listed */
  }
}

// ---- registered plans ---------------------------------------------------------------------------

type Registered =
  | { kind: "install"; planKind: "add" | "update"; groups: Array<{ hash: string; packages: string[]; toSd: boolean }>; description: string; bytes: number }
  | { kind: "uninstall"; hash: string; items: Array<{ title_id: string; cascade: boolean }>; options: Record<string, unknown>; names: string[]; description: string; bytes: number }
  | { kind: "move"; hash: string; titleId: string; to: "nand" | "sd"; name: string; bytes: number }
  | { kind: "repair"; hash: string; titleId: string; choice: string; to: "nand" | "sd"; name: string }
  | { kind: "fix"; hash: string; description: string };

interface FoundEntry {
  packages: string[];
  name: string;
  iconUrl?: string;
  applicationId: string;
  state: FoundGame["state"];
  /** Where the engine would put it ("sd" or "nand"). */
  storage: "sd" | "nand";
  /** A library game already on the card: its update and extras go where its base lives, whatever the person chose for new games. */
  fixedStorage?: "sd" | "nand";
}

interface HelperRaw {
  platform_supported?: boolean;
  helper_installed?: boolean;
  passwordless?: boolean | null;
  setup_command?: string | null;
  /** Writing is possible now: through the passwordless helper or the system's own prompt. */
  ready?: boolean;
  method?: "passwordless_helper" | "os_prompt" | "none" | "helper_needs_reinstall";
  /** The installed helper's state, decided by its protocol number: `current`, `needs_reinstall`, `not_installed` or `not_applicable`. */
  helper_state?: "current" | "needs_reinstall" | "not_installed" | "not_applicable";
  /** In plain words, why an installed helper must be installed again. */
  reinstall_reason?: string | null;
}

const toNand = (to: StorageKind): "nand" | "sd" => (to === "card" ? "sd" : "nand");

export function createRealApi(): GamesApi & { setKeysPath: (path: string) => void } {
  const registry = new Map<string, Registered>();
  const found = new Map<string, FoundEntry>();
  const offers = new Map<string, Map<string, UpdateOffer>>();
  const extraCounts = new Map<string, Map<string, number>>();
  /** What the last scan of each card left out for lack of room: the kind (update or extra) and the bytes it would need. */
  const noRoom = new Map<string, Array<{ kind: "update" | "extra"; bytes: number }>>();
  const gamesCache = new Map<string, Game[]>();
  const gamesInflight = new Map<string, Promise<Game[]>>();
  const iconCache = new Map<string, Promise<string | undefined>>();
  const healthCache = new Map<string, { at: number; report: Promise<RustHealth> }>();
  const cardHealthState = new Map<string, CardInfo["health"]>();
  let lastScan: Array<{ label: string; readable: boolean; files_found: number }> = [];
  let keysPath = "";
  let heavy: Promise<unknown> = Promise.resolve();

  /** Scans, health reports and builds hold the engine's one-operation lock: run them one after another. */
  const serial = <T,>(work: () => Promise<T>): Promise<T> => {
    const next = heavy.then(work, work);
    heavy = next.catch(() => undefined);
    return next;
  };

  const ensureKeys = async (): Promise<string> => {
    if (keysPath) return keysPath;
    const status = await call<{ found: boolean; path?: string | null; readable?: boolean }>("cmd_keys_status");
    if (!status.found || !status.path || status.readable === false) fail("keys_missing", "prod.keys was not found");
    keysPath = status.path as string;
    return keysPath;
  };

  // The permission step ----------------------------------------------------------------------------
  const helperRaw = () => call<HelperRaw>("cmd_games_helper_status");
  const helperReady = (h: HelperRaw) =>
    h.ready !== undefined ? h.ready : Boolean(h.helper_installed) && h.passwordless !== false;
  /** Before anything is built: a build that cannot be applied would leave half a move behind. */
  async function requireHelper() {
    const h = await helperRaw();
    if (h.platform_supported === false) fail("unsupported", "raw card writing needs Linux");
    if (h.helper_state === "needs_reinstall") fail("helper_outdated", h.reinstall_reason ?? "the card-write helper is out of date", h.setup_command ?? undefined);
    if (!helperReady(h)) fail("helper_missing", "the card-write helper is not installed", h.setup_command ?? undefined);
  }

  // Icons ------------------------------------------------------------------------------------------
  const iconOf = (path: string): Promise<string | undefined> => {
    let cached = iconCache.get(path);
    if (!cached) {
      cached = invoke<string>("cmd_games_icon", { path }).then(
        (url) => url,
        () => undefined,
      );
      iconCache.set(path, cached);
    }
    return cached;
  };

  /** The picture of each library game by application id: what Add games ticks is planned and reviewed with the same cover the list showed. */
  const libraryCovers = new Map<string, string>();
  const rememberIcons = (rows: Array<{ id: string; iconPath?: string }>) => {
    for (const row of rows) if (row.iconPath) libraryCovers.set(row.id, row.iconPath);
  };

  async function loadIcons(paths: string[]): Promise<Map<string, string>> {
    const result = new Map<string, string>();
    const queue = [...new Set(paths)];
    const worker = async () => {
      for (let path = queue.pop(); path !== undefined; path = queue.pop()) {
        const url = await iconOf(path);
        if (url) result.set(path, url);
      }
    };
    await Promise.all(Array.from({ length: Math.min(6, queue.length) }, worker));
    return result;
  }

  // Health (one report feeds Card health and Make room) --------------------------------------------
  function healthOf(cardId: string, force = false): Promise<RustHealth> {
    const hit = healthCache.get(cardId);
    if (hit && !force && Date.now() - hit.at < HEALTH_TTL_MS) return hit.report;
    const report = serial(() => call<RustHealth>("cmd_games_card_health", { target: targetOf(cardId) }));
    healthCache.set(cardId, { at: Date.now(), report });
    report.then(
      (r) => {
        // Only a real problem says "Has a problem"; a check that could not run is "Not checked yet", never a problem.
        cardHealthState.set(cardId, r.overall === "good" ? "ok" : r.overall === "problem" ? "problem" : r.overall === "not_checked" ? "unknown" : "attention");
      },
      () => healthCache.delete(cardId),
    );
    return report;
  }
  /** Where each card's games live (the engine's `facts.games`), kept for a short while so the screens do not ask again at every tab. */
  const gamesFactsCache = new Map<string, { at: number; facts: Promise<CardGames> }>();
  const forgetCard = (cardId: string) => {
    gamesFactsCache.delete(cardId);
    healthCache.delete(cardId);
    gamesCache.delete(cardId);
  };

  // Games ------------------------------------------------------------------------------------------
  function withOffers(cardId: string, games: Game[]): Game[] {
    const o = offers.get(cardId);
    const e = extraCounts.get(cardId);
    return games.map((g) => ({ ...g, update: o?.get(g.id) ?? g.update, extraMissing: e?.get(g.id) ?? g.extraMissing }));
  }

  /** Screens listening to the staged read of a card's games (the read itself is shared, so every listener hears it). */
  const gamesListeners = new Map<string, Set<ProgressListener>>();
  const GAMES_STAGES = new Set(["read", "metadata", "remembered"]);

  function loadGames(cardId: string, onProgress?: ProgressListener): Promise<Game[]> {
    if (onProgress) gamesListeners.set(cardId, (gamesListeners.get(cardId) ?? new Set()).add(onProgress));
    const running = gamesInflight.get(cardId);
    if (running) return running;
    const job = (async () => {
      let stop: (() => void) | undefined;
      try {
        // The engine says where it is (the console's list, then each name, then the remembered names) on the usual progress channel.
        stop = await listen<ProgressPayload>(PROGRESS_EVENT, (event) => {
          const p = event.payload;
          if (!GAMES_STAGES.has(p.stage)) return;
          const out: JobProgress = { stage: p.stage, message: p.message, done: p.done ?? undefined, total: p.total ?? undefined, ...foundOf(p) };
          gamesListeners.get(cardId)?.forEach((listener) => listener(out));
        });
      } catch {
        /* no progress channel: the final list still arrives */
      }
      try {
        return await readGames(cardId);
      } finally {
        stop?.();
        gamesListeners.delete(cardId);
      }
    })();
    gamesInflight.set(cardId, job);
    const clear = () => gamesInflight.delete(cardId);
    job.then(clear, clear);
    return job;
  }

  async function readGames(cardId: string): Promise<Game[]> {
    {
      const view = await call<RustInstalled>("cmd_games_installed", { target: targetOf(cardId) });
      const icons = await loadIcons(Object.values(view.meta ?? {}).flatMap((m) => (m.icon_path ? [m.icon_path] : [])));
      const played = new Map<string, number>();
      try {
        const health = await healthCache.get(cardId)?.report;
        health?.space_map?.forEach((e) => e.last_played && played.set(e.application_id, e.last_played));
      } catch {
        /* no play times */
      }
      const games = mapInstalled(view, (p) => icons.get(p)).map((g) => ({ ...g, lastPlayed: played.get(g.id) }));
      gamesCache.set(cardId, games);
      return games;
    }
  }

  const gamesOf = async (cardId: string) => gamesCache.get(cardId) ?? loadGames(cardId);

  async function cardOf(cardId: string): Promise<CardInfo | undefined> {
    return (await api.listCards()).find((c) => c.id === cardId);
  }

  // Plans: the shared finishing touch -----------------------------------------------------------
  async function finishPlan(plan: Plan): Promise<Plan> {
    let needsHelper = false;
    const refusals: PlanRefusal[] = [...plan.refusals];
    try {
      const h = await helperRaw();
      if (h.platform_supported === false) refusals.push({ code: "no_direct_write" });
      else needsHelper = !helperReady(h);
    } catch {
      /* unknown: the run checks again before it builds anything */
    }
    return { ...plan, refusals, needsHelper };
  }

  /** The chosen ids split by where they go: games already on the card keep their storage, the rest follow the person's choice. */
  function storageGroups(selection: AddSelection): Array<{ toSd: boolean; ids: string[] }> {
    const wanted = selection.storage === "card";
    const buckets = new Map<boolean, string[]>();
    for (const id of selection.foundIds) {
      const fixed = found.get(id)?.fixedStorage;
      const toSd = fixed ? fixed === "sd" : wanted;
      buckets.set(toSd, [...(buckets.get(toSd) ?? []), id]);
    }
    return [...buckets].map(([toSd, ids]) => ({ toSd, ids }));
  }

  function addGameNames(selection: AddSelection) {
    const names = new Map<string, { name: string; iconUrl?: string; id?: string }>();
    const packages: string[] = [];
    for (const id of selection.foundIds) {
      const entry = found.get(id);
      if (!entry) continue;
      for (const p of entry.packages) {
        if (!names.has(p)) {
          names.set(p, { name: entry.name, iconUrl: entry.iconUrl, id });
          packages.push(p);
        }
      }
    }
    return { names, packages };
  }

  // The runner -----------------------------------------------------------------------------------
  interface Built {
    delta?: { path: string; delta_id: string } | null;
    report?: { sd_cleanup?: { pending?: boolean } | null; exports?: Array<{ path: string; name?: string }> } | null;
  }
  interface Finished {
    already_complete?: boolean;
  }

  /** Applies a delta (the one-time permission step) and returns the undo file the card writer saved. */
  async function applyDelta(delta: { path: string; delta_id: string }): Promise<{ undo?: string }> {
    const applied = await call<{ applied: boolean; undo_file?: string | null }>("cmd_games_delta_apply", { path: delta.path, confirm: delta.delta_id });
    return { undo: applied.undo_file ?? undefined };
  }

  /** "Show after": the card is read again and compared with what the delta promised. */
  async function checked(cardId: string, delta: { path: string }): Promise<boolean> {
    try {
      const v = await call<{ already_applied: boolean }>("cmd_games_delta_verify", { path: delta.path, image: cardId });
      return v.already_applied;
    } catch {
      return false;
    }
  }

  const doneSummary = (verified: boolean) => t(verified ? "run.done" : "run.done.unchecked");

  function remember(entry: JournalEntry) {
    writeJournal([entry, ...readJournal()]);
  }

  /** Bookkeeping: the undo file of a move or a removal is the card writer's safety net, not something to offer. */
  function hideUndoFiles(cardId: string, undoFiles: string[]) {
    if (undoFiles.length > 0) remember({ id: `hide:${undoFiles[0]}`, cardId, at: Math.floor(Date.now() / 1000), description: "", sizeBytes: 0, undoFiles, hidden: true });
  }

  async function runInstallLike(cardId: string, planId: string, entry: Extract<Registered, { kind: "install" | "fix" }>, step: Step): Promise<RunResult> {
    const deltas: Array<{ path: string; delta_id: string }> = [];
    const total = 3;
    step(0, total, t("run.step.build"));
    if (entry.kind === "fix") {
      const built = await call<Built>("cmd_games_fix_build", { target: targetOf(cardId), output: {}, confirm: entry.hash });
      if (built.delta) deltas.push(built.delta);
    } else {
      for (const g of entry.groups) {
        const built = await call<Built>("cmd_games_install_build", { target: targetOf(cardId), packages: g.packages, options: { to_sd: g.toSd }, output: {}, confirm: g.hash });
        if (built.delta) deltas.push(built.delta);
      }
    }
    step(1, total, t("run.step.apply"));
    const undoFiles: string[] = [];
    for (const d of deltas) {
      const applied = await applyDelta(d);
      if (applied.undo) undoFiles.push(applied.undo);
    }
    step(2, total, t("run.step.check"));
    let verified = true;
    for (const d of deltas) verified = (await checked(cardId, d)) && verified;
    step(3, total, t("run.step.check"));
    registry.delete(planId);
    forgetCard(cardId);
    let undoId: string | undefined;
    if (undoFiles.length > 0) {
      undoId = undoFiles[0];
      const what = entry.kind === "fix" ? "undo.entry.fix" : entry.planKind === "update" ? "undo.entry.update" : "undo.entry.add";
      remember({ id: undoId, cardId, at: Math.floor(Date.now() / 1000), description: t(what as StringKey, { games: entry.description }), sizeBytes: entry.kind === "fix" ? 0 : entry.bytes, undoFiles });
    }
    return { undoId, summary: doneSummary(verified) };
  }

  /** Removing is final: one plan, one delta for all games (optionally after saving NSP copies), then the card's half. No undo. */
  async function runRemoval(cardId: string, planId: string, entry: Extract<Registered, { kind: "uninstall" }>, step: Step): Promise<RunResult> {
    const target = targetOf(cardId);
    step(0, 4, entry.options.export_first ? t("remove.step.export") : t("remove.step.build"));
    const built = await call<Built>("cmd_games_uninstall_bulk_build", { target, items: entry.items, options: entry.options, output: {}, confirm: entry.hash });
    step(1, 4, t("run.step.apply"));
    let verified = true;
    if (built.delta) {
      const applied = await applyDelta(built.delta);
      // The delta's undo file would put back records whose files are about to go: never offered.
      if (applied.undo) hideUndoFiles(cardId, [applied.undo]);
      verified = await checked(cardId, built.delta);
    }
    step(2, 4, t("remove.step.finish"));
    // Games stored on the memory card keep their files until the delta is applied; the finish step deletes them (safe to repeat).
    if (built.report?.sd_cleanup?.pending) await call("cmd_games_uninstall_finish", { target, titleId: entry.items[0].title_id, confirm: entry.items[0].title_id });
    step(3, 4, t("run.step.check"));
    registry.delete(planId);
    forgetCard(cardId);
    const copies = (built.report?.exports ?? []).map((e) => e.path);
    return { summary: doneSummary(verified), removed: entry.names, copies: copies.length > 0 ? copies : undefined };
  }

  async function runMove(cardId: string, planId: string, entry: Extract<Registered, { kind: "move" }>, step: Step): Promise<RunResult> {
    const target = targetOf(cardId);
    const undoFiles: string[] = [];
    let verified = true;
    step(0, 4, t(entry.to === "sd" ? "move.step.copy.card" : "move.step.copy.console"));
    const built = await call<Built>("cmd_games_move_build", { target, titleId: entry.titleId, to: entry.to, options: { fast: false }, output: {}, confirm: entry.hash });
    if (built.delta) {
      step(1, 4, t("move.step.permission"));
      const applied = await applyDelta(built.delta);
      if (applied.undo) undoFiles.push(applied.undo);
      verified = await checked(cardId, built.delta);
    }
    step(2, 4, t("move.step.tidy"));
    // Safe to repeat: when nothing is left to tidy the engine answers already_complete instead of refusing.
    await call<Finished>("cmd_games_move_finish", { target, titleId: entry.titleId, to: entry.to, options: { fast: false }, confirm: entry.titleId });
    step(3, 4, t("move.step.check"));
    registry.delete(planId);
    forgetCard(cardId);
    // Going back is moving the game back; the raw undo file is the card writer's safety net and is not offered.
    hideUndoFiles(cardId, undoFiles);
    return { summary: doneSummary(verified) };
  }

  /** Finishing or undoing a half-done move: the same four steps as a move, with the choice the person made. */
  async function runRepair(cardId: string, planId: string, entry: Extract<Registered, { kind: "repair" }>, step: Step): Promise<RunResult> {
    const target = targetOf(cardId);
    const undoFiles: string[] = [];
    let verified = true;
    step(0, 4, t(entry.to === "sd" ? "move.step.copy.card" : "move.step.copy.console"));
    const built = await call<Built>("cmd_games_move_repair_build", { target, titleId: entry.titleId, choice: entry.choice, options: { fast: false }, output: {}, confirm: entry.hash });
    if (built.delta) {
      step(1, 4, t("move.step.permission"));
      const applied = await applyDelta(built.delta);
      if (applied.undo) undoFiles.push(applied.undo);
      verified = await checked(cardId, built.delta);
    }
    step(2, 4, t("move.step.tidy"));
    await call<Finished>("cmd_games_move_finish", { target, titleId: entry.titleId, to: entry.to, options: { fast: false }, confirm: entry.titleId });
    step(3, 4, t("move.step.check"));
    registry.delete(planId);
    forgetCard(cardId);
    hideUndoFiles(cardId, undoFiles);
    return { summary: verified ? t("repair.done", { name: entry.name }) : `${t("repair.done", { name: entry.name })} ${t("run.done.unchecked")}` };
  }

  /** Undo of a change made by deltas (an install, an update, a fix): apply the undo files newest first. */
  async function undoDeltas(cardId: string, entry: JournalEntry | undefined, undoId: string, step: Step): Promise<RunResult> {
    const files = entry?.undoFiles ? [...entry.undoFiles].reverse() : [undoId];
    for (const [i, path] of files.entries()) {
      step(i, files.length, t("undo.step.restore"));
      const info = await call<{ delta_id: string }>("cmd_games_delta_info", { path });
      const result = await call<{ undo_file?: string | null }>("cmd_games_undo", { undoFile: path, confirm: info.delta_id });
      // Putting back writes its own undo file; keep it out of the list.
      if (result.undo_file) remember({ id: result.undo_file, cardId, at: Math.floor(Date.now() / 1000), description: "", sizeBytes: 0, undoFiles: [result.undo_file], hidden: true });
    }
    if (entry) writeJournal(readJournal().map((j) => (j.id === entry.id ? { ...j, done: true } : j)));
    forgetCard(cardId);
    return { summary: t("backups.done") };
  }

  // ---- the interface --------------------------------------------------------------------------
  const api: GamesApi & { setKeysPath: (path: string) => void } = {
    ...createRealFolderApi(call),
    setKeysPath(path) {
      keysPath = path;
    },

    async listCards() {
      const cards = await call<RustCard[]>("cmd_games_cards");
      return cards.map((c) => {
        const base = mapCard(c);
        return { ...base, health: cardHealthState.get(base.id) ?? "unknown" };
      });
    },

    async listGames(cardId, onProgress) {
      return withOffers(cardId, await loadGames(cardId, onProgress));
    },

    // A list kept by the data store is read once; what the last look for updates found is put on it again at every use (a game that has an update now shows it, one that no longer does does not).
    overlayGames(cardId, games) {
      const o = offers.get(cardId);
      const e = extraCounts.get(cardId);
      return games.map((g) => ({ ...g, update: o?.get(g.id), extraMissing: e?.get(g.id) ?? 0 }));
    },

    async cardGames(cardId) {
      const hit = gamesFactsCache.get(cardId);
      if (hit && Date.now() - hit.at < HEALTH_TTL_MS) return hit.facts;
      const facts = call<CareCardsView>("cmd_care_cards").then((view) => {
        const found = view.cards.find((c) => c.id === cardId);
        return mapCardGames(found?.facts?.games, { keys_source: found?.facts?.keys_source, console_fingerprint: found?.facts?.console_fingerprint });
      });
      gamesFactsCache.set(cardId, { at: Date.now(), facts });
      facts.catch(() => gamesFactsCache.delete(cardId));
      return facts;
    },

    async namesDbStatus(): Promise<NamesDb> {
      return mapNamesDb(await call<RustNamesDb>("cmd_names_db_status"));
    },

    async namesDbUpdate(options = {}): Promise<NamesDbUpdate> {
      try {
        return mapNamesDbUpdate(await call("cmd_names_db_update", { request: { auto: options.auto === true } }));
      } catch {
        // Offline or refused: the list on this computer, if any, keeps working; the screen says so quietly.
        let status: NamesDb;
        try {
          status = mapNamesDb(await call<RustNamesDb>("cmd_names_db_status"));
        } catch {
          status = mapNamesDb(null);
        }
        return { result: "offline", changed: false, status };
      }
    },

    async namesDbSettings(change): Promise<NamesDb> {
      const body: { keep_up_to_date?: boolean; fetch_pictures?: boolean } = {};
      if (change.keepUpToDate !== undefined) body.keep_up_to_date = change.keepUpToDate;
      if (change.fetchPictures !== undefined) body.fetch_pictures = change.fetchPictures;
      return mapNamesDb(await call<RustNamesDb>("cmd_names_db_settings", { change: body }));
    },

    async namesDbPictures(titleIds): Promise<number> {
      if (titleIds.length === 0) return 0;
      try {
        const done = await call<{ fetched?: number }>("cmd_names_db_pictures", { request: { title_ids: titleIds } });
        return done.fetched ?? 0;
      } catch {
        // The switch is off, or nobody answered: the monogram stays, honestly.
        return 0;
      }
    },

    async storageStatus() {
      return mapStorageStatus(await storageCall<RustStorageStatus>("cmd_storage_status"));
    },

    async storagePlan(request) {
      return mapStoragePlan(await storageCall<RustStoragePlan>("cmd_storage_plan", { request: toRustStorage(request) }));
    },

    async storageFree(request, confirm) {
      return mapStorageOutcome(await storageCall<RustStorageOutcome>("cmd_storage_free", { request: toRustStorage(request), confirm }));
    },

    async storageSettings(change) {
      const body: { auto_free?: boolean; downloads_days?: number; keep_per_card?: number } = {};
      if (change.autoFree !== undefined) body.auto_free = change.autoFree;
      if (change.downloadsDays !== undefined) body.downloads_days = change.downloadsDays;
      if (change.keepPerCard !== undefined) body.keep_per_card = change.keepPerCard;
      return mapStorageSettings(await storageCall<RustStorageSettings>("cmd_storage_settings", { change: body }));
    },

    async emummcGames(cardId): Promise<EmummcGames> {
      const view = await call<RustEmummcGames>("cmd_games_emummc_games", { target: targetOf(cardId) });
      const icons = await loadIcons(Object.values(view.meta ?? {}).flatMap((m) => (m.icon_path ? [m.icon_path] : [])));
      const games = mapInstalled({ inventory: view.inventory, meta: view.meta, parts: view.parts }, (p) => icons.get(p));
      return {
        applicable: view.applicable === true,
        readable: view.readable === true,
        ...(view.firmware ? { firmware: view.firmware } : {}),
        games,
        recordedOnCard: view.recorded_on_card ?? 0,
        ...(view.why ? { why: { whatHappened: view.why.what_happened, stillSafe: view.why.still_safe, whatToDo: view.why.what_to_do } } : {}),
      };
    },

    async keyFile(cardId): Promise<KeyFile> {
      const status = await call<{ found?: boolean; source?: string | null; console_fingerprint?: string | null; newest_key_generation?: number | null }>("cmd_keys_status");
      const source = status.source === "sd_card" ? "card_file" : status.source === "home_folder" || status.source === "environment" || status.source === "workspace" ? status.source : null;
      void cardId;
      return { found: status.found === true, source, consoleFingerprint: status.console_fingerprint ?? null, ...(status.newest_key_generation != null ? { newestGeneration: status.newest_key_generation.toString(16) } : {}) };
    },

    async getGame(cardId, gameId): Promise<GameDetail> {
      const detail = await call<{ app: RustApp; meta?: RustMeta | null }>("cmd_games_title_detail", { target: targetOf(cardId), titleId: gameId });
      const icon = detail.meta?.icon_path ? await iconOf(detail.meta.icon_path) : undefined;
      const game = mapApp(detail.app, detail.meta, icon);
      return { ...game, languages: [], ticketCount: detail.app.records.filter((r) => r.ticket != null).length };
    },

    async librarySources() {
      const config = await call<{ sources: Array<{ label: string; path: string; priority: number; enabled: boolean }> }>("cmd_games_library_config");
      // What the saved index holds per folder: right before any scan has run in this session (a count kept only in memory was the "0 game files" bug).
      const saved = new Map<string, { files: number; reachable: boolean | null }>();
      try {
        const view = await call<{ folders: RustFolder[] }>("cmd_games_library_folders");
        for (const f of view.folders) saved.set(f.label, { files: f.counts?.files ?? 0, reachable: f.reachable ?? null });
      } catch {
        /* an older engine without the command: only this session's scan is known */
      }
      return config.sources.map((s): LibrarySource => {
        const seen = lastScan.find((x) => x.label === s.label);
        const before = saved.get(s.label);
        return { id: s.label, label: s.label, path: s.path, priority: s.priority, enabled: s.enabled, files: seen?.files_found ?? before?.files ?? 0, reachable: seen?.readable ?? before?.reachable ?? true };
      });
    },

    async saveLibrarySources(sources) {
      const config = await call<{ version?: number; sources: Array<Record<string, unknown>> }>("cmd_games_library_config");
      const old = new Map(config.sources.map((s) => [String(s.label), s]));
      const next = { ...config, sources: sources.map((s) => ({ include: [], exclude: [], ...old.get(s.label), label: s.label, path: s.path, priority: s.priority, enabled: s.enabled })) };
      await call<void>("cmd_games_library_set_config", { config: next });
      return api.librarySources();
    },

    async libraryFolders() {
      return mapFolders(await call<{ folders: RustFolder[]; packages?: number; last_scan?: number | null }>("cmd_games_library_folders"));
    },

    async saveLibraryFolders(folders: LibraryFolderEdit[]) {
      const config = await call<{ version?: number; sources: Array<Record<string, unknown>> }>("cmd_games_library_config");
      const old = new Map(config.sources.map((s) => [String(s.label), s]));
      const next = { ...config, sources: folders.map((f) => ({ include: [], exclude: [], ...old.get(f.label), label: f.label, path: f.path, priority: f.priority, enabled: f.enabled, purpose: f.purpose })) };
      await call<void>("cmd_games_library_set_config", { config: next });
      return api.libraryFolders();
    },

    async scanLibraryFolders(options, onProgress): Promise<LibraryScanSummary> {
      const keys = await ensureKeys();
      let stop: (() => void) | undefined;
      if (onProgress) {
        stop = await listen<RustProgress>(PROGRESS_EVENT, (event) => {
          const mapped = mapScanEvent(event.payload);
          if (mapped) onProgress(mapped);
        });
      }
      try {
        const report = await serial(() => call<{ sources?: typeof lastScan; packages?: number; inspected?: number; reused?: number; failed?: number; cancelled?: boolean; elapsed_ms?: number }>("cmd_games_library_scan", { keys, request: { rescan: options?.rescan === true, ...(options?.folder ? { folder: options.folder } : {}) } }));
        lastScan = report.sources ?? lastScan;
        return mapScanSummary(report);
      } finally {
        stop?.();
      }
    },

    async libraryList(query: LibraryQuery): Promise<LibraryList> {
      const request = { query: query.query, filters: query.filters, folder: query.folder ?? null, sort: query.sort, group: query.group, offset: 0, limit: 5000 };
      try {
        const list = mapList(await call<RustList>("cmd_games_library_list", { target: query.cardId ? targetOf(query.cardId) : null, request }));
        rememberIcons(list.rows);
        return list;
      } catch (raw) {
        // A card that cannot be read right now must not hide the library: show it without the comparison.
        if (!query.cardId) throw raw;
        const list = mapList(await call<RustList>("cmd_games_library_list", { target: null, request }));
        rememberIcons(list.rows);
        return list;
      }
    },

    async libraryGame(applicationId, cardId): Promise<LibraryGameDetail> {
      const args = { target: cardId ? targetOf(cardId) : null, applicationId };
      try {
        return mapDetail(await call<RustDetail>("cmd_games_library_game", args));
      } catch (raw) {
        if (!cardId) throw raw;
        return mapDetail(await call<RustDetail>("cmd_games_library_game", { ...args, target: null }));
      }
    },

    async librarySelect(cardId, items: LibrarySelectItem[]): Promise<LibrarySelection> {
      const raw = await call<RustSelection>("cmd_games_library_select", { target: cardId ? targetOf(cardId) : null, request: { items: items.map((i) => ({ application_id: i.applicationId, title_ids: i.titleIds ?? [] })) } });
      for (const item of items) {
        const key = selectionKey(item);
        const game = raw.games.find((g) => g.application_id === item.applicationId);
        const packages = raw.packages.filter((p) => p.application_id === item.applicationId);
        if (!game || packages.length === 0) {
          found.delete(key);
          continue;
        }
        const kinds = new Set(game.parts.map((p) => p.kind));
        const storage = packages.find((p) => p.storage)?.storage;
        const cover = libraryCovers.get(item.applicationId);
        const iconUrl = cover ? await iconOf(cover) : undefined;
        found.set(key, { packages: packages.map((p) => p.path), name: game.label, ...(iconUrl ? { iconUrl } : {}), applicationId: item.applicationId, state: kinds.has("application") ? "new" : kinds.has("patch") ? "update" : "extra", storage: storage === "nand" ? "nand" : "sd", fixedStorage: storage === "nand" || storage === "sd" ? storage : undefined });
      }
      return mapSelection(raw);
    },

    libraryIcon: (iconPath: string) => iconOf(iconPath),

    async scanLibrary(cardId, onProgress, scanOptions): Promise<FoundGame[]> {
      const keys = await ensureKeys();
      const report = await withProgress(onProgress, () => serial(() => call<{ sources?: typeof lastScan }>("cmd_games_library_scan", { keys, request: { rescan: false } })));
      lastScan = report.sources ?? [];
      const view = await call<{
        plan: {
          actions: Array<{
            kind: string;
            application_id: string;
            to_version?: number | null;
            bytes: number;
            selected: boolean;
            package?: { path: string; source: string; display_hint: string; size_bytes: number } | null;
            storage?: string | null;
            verdict?: { installable: boolean; refusals?: unknown[]; no_space?: boolean } | null;
          }>;
          blocked: Array<{ kind?: string; application_id: string; bytes?: number; package?: { path: string; display_hint: string; source: string } | null; verdict?: { no_space?: boolean } | null }>;
        };
      }>("cmd_games_library_plan", { target: targetOf(cardId), request: { include_dlc: true, include_installs: scanOptions?.installs !== false } });
      const games = new Map((await gamesOf(cardId)).map((g) => [g.id, g]));
      // A scan replaces only its own earlier results. What the person ticked on Add games (`lib:` keys, kept by `librarySelect`) stays, so looking again for updates never empties that screen.
      for (const key of [...found.keys()]) if (!isLibraryKey(key)) found.delete(key);
      const cardOffers = new Map<string, UpdateOffer>();
      const cardExtras = new Map<string, number>();
      const cardNoRoom: Array<{ kind: "update" | "extra"; bytes: number }> = [];
      const out: FoundGame[] = [];
      for (const [index, a] of view.plan.actions.entries()) {
        const state: FoundGame["state"] | null = a.kind === "install" ? "new" : a.kind === "update" ? "update" : a.kind === "add_dlc" ? "extra" : null;
        if (!state || !a.package) continue;
        const refused = a.verdict?.installable === false;
        if (!a.selected && !refused) continue;
        const known = games.get(a.application_id);
        const id = `${a.application_id}:${a.kind}:${index}`;
        const name = known?.name ?? a.package.display_hint;
        const brings = state === "new" ? t("found.brings.game") : state === "update" ? t("found.brings.update") : t("found.brings.extra");
        if (refused) {
          // A package refused for lack of space is "does not fit", not damaged.
          const noSpace = a.verdict?.no_space === true;
          if (noSpace && state !== "new") cardNoRoom.push({ kind: state, bytes: a.bytes });
          out.push({ id, name, publisher: known?.publisher ?? "", iconUrl: known?.iconUrl, sizeBytes: noSpace ? a.bytes : 0, state: "problem", brings: [], sourceLabel: a.package.source, problem: noSpace ? "no_space" : "content_missing" });
          continue;
        }
        found.set(id, { packages: [a.package.path], name, iconUrl: known?.iconUrl, applicationId: a.application_id, state, storage: a.storage === "sd" ? "sd" : "nand" });
        if (state === "update") cardOffers.set(a.application_id, { toVersion: t("update.release", { number: releaseNumber(a.to_version ?? 0) }), sizeBytes: a.bytes, sourceLabel: a.package.source });
        if (state === "extra") cardExtras.set(a.application_id, (cardExtras.get(a.application_id) ?? 0) + 1);
        out.push({ id, name, publisher: known?.publisher ?? "", iconUrl: known?.iconUrl, sizeBytes: a.bytes, state, brings: [brings], sourceLabel: a.package.source });
      }
      for (const b of view.plan.blocked) {
        const noSpace = b.verdict?.no_space === true;
        if (noSpace && b.kind !== "install") cardNoRoom.push({ kind: b.kind === "add_dlc" ? "extra" : "update", bytes: b.bytes ?? 0 });
        out.push({ id: `blocked:${b.application_id}`, name: b.package?.display_hint ?? t("games.unnamed"), publisher: "", sizeBytes: noSpace ? (b.bytes ?? 0) : 0, state: "problem", brings: [], sourceLabel: b.package?.source ?? "", problem: noSpace ? "no_space" : "content_missing" });
      }
      offers.set(cardId, cardOffers);
      noRoom.set(cardId, cardNoRoom);
      extraCounts.set(cardId, cardExtras);
      return out;
    },

    async checkSpace(cardId, selection: AddSelection): Promise<SpaceCheck> {
      const groups = storageGroups(selection);
      const empty = (storage: StorageKind): SpaceCheck => ({ storage, neededBytes: 0, freeBytes: null, overByBytes: 0, fits: true, suggestions: [] });
      if (groups.length <= 1) {
        const toSd = groups[0]?.toSd ?? selection.storage === "card";
        const storage: StorageKind = toSd ? "card" : "console";
        const { names, packages } = addGameNames({ foundIds: groups[0]?.ids ?? [], storage });
        if (packages.length === 0) return empty(storage);
        const view = await call<RustInstallPlanView>("cmd_games_install_plan", { target: targetOf(cardId), packages, options: { to_sd: toSd } });
        return mapSpace(view, { names, freeBytes: null, storage }) ?? { storage, neededBytes: view.bytes_to_copy, freeBytes: null, overByBytes: 0, fits: true, suggestions: [] };
      }
      // Games already on the card keep their storage: one check per storage, the one that does not fit (else the card's) is shown.
      const checks: SpaceCheck[] = [];
      for (const group of groups) {
        const storage: StorageKind = group.toSd ? "card" : "console";
        const { names, packages } = addGameNames({ foundIds: group.ids, storage });
        if (packages.length === 0) continue;
        const view = await call<RustInstallPlanView>("cmd_games_install_plan", { target: targetOf(cardId), packages, options: { to_sd: group.toSd } });
        checks.push(mapSpace(view, { names, freeBytes: null, storage }) ?? { storage, neededBytes: view.bytes_to_copy, freeBytes: null, overByBytes: 0, fits: true, suggestions: [] });
      }
      return checks.find((c) => !c.fits) ?? checks.find((c) => c.storage === "card") ?? checks[0] ?? empty("card");
    },

    async planAdd(cardId, selection: AddSelection): Promise<Plan> {
      const groups = storageGroups(selection);
      if (groups.length <= 1) {
        const toSd = groups[0]?.toSd ?? selection.storage === "card";
        const storage: StorageKind = toSd ? "card" : "console";
        const { names, packages } = addGameNames({ foundIds: groups[0]?.ids ?? [], storage });
        const view = await call<RustInstallPlanView>("cmd_games_install_plan", { target: targetOf(cardId), packages, options: { to_sd: toSd } });
        const card = await cardOf(cardId);
        const plan = await finishPlan(mapInstallPlan("add", view, { names, freeBytes: card?.freeBytes ?? null, storage }));
        registry.set(plan.id, { kind: "install", planKind: "add", groups: [{ hash: view.plan_hash, packages, toSd }], description: plan.items.map((i) => i.gameName).join(", "), bytes: plan.bytesAdded });
        return plan;
      }
      // New games go where the person chose; a game already on the card keeps its storage. One plan, one group per storage.
      const card = await cardOf(cardId);
      const regGroups: Array<{ hash: string; packages: string[]; toSd: boolean }> = [];
      const views: RustInstallPlanView[] = [];
      const names = new Map<string, { name: string; iconUrl?: string; id?: string }>();
      const spaces: SpaceCheck[] = [];
      for (const group of groups) {
        const storage: StorageKind = group.toSd ? "card" : "console";
        const picked = addGameNames({ foundIds: group.ids, storage });
        if (picked.packages.length === 0) continue;
        picked.names.forEach((v, k) => names.set(k, v));
        const view = await call<RustInstallPlanView>("cmd_games_install_plan", { target: targetOf(cardId), packages: picked.packages, options: { to_sd: group.toSd } });
        views.push(view);
        regGroups.push({ hash: view.plan_hash, packages: picked.packages, toSd: group.toSd });
        const space = mapSpace(view, { names, freeBytes: null, storage });
        if (space) spaces.push(space);
      }
      const merged: RustInstallPlanView = { packages: views.flatMap((v) => v.packages), installable: views.every((v) => v.installable), bytes_to_copy: views.reduce((sum, v) => sum + v.bytes_to_copy, 0), plan_hash: regGroups.map((g) => g.hash).join("+") };
      const plan = await finishPlan(mapInstallPlan("add", merged, { names, freeBytes: card?.freeBytes ?? null, storage: selection.storage }));
      plan.space = spaces.find((x) => !x.fits) ?? spaces.find((x) => x.storage === "card") ?? spaces[0];
      registry.set(plan.id, { kind: "install", planKind: "add", groups: regGroups, description: plan.items.map((i) => i.gameName).join(", "), bytes: plan.bytesAdded });
      return plan;
    },

    async planUpdates(cardId, exclude = [], options = {}) {
      // Only what the games already on this card can use: planning installs of every game in the folders took half a minute and listed hundreds of things for games that are not here.
      const scan = await api.scanLibrary(cardId, undefined, { installs: false });
      const only = options.only;
      const all = scan.filter((f) => (f.state === "update" || (f.state === "extra" && options.extras !== false)) && (!only || only.includes(found.get(f.id)?.applicationId ?? "")));
      // Big ones wait for the person's say-so (the "ask me before" setting): they are left out and counted, not hidden.
      const big = new Set(options.skipOverBytes ? all.filter((u) => u.sizeBytes > (options.skipOverBytes ?? 0)).map((u) => u.id) : []);
      const updates = all.filter((u) => !exclude.includes(u.id) && !big.has(u.id));
      // Updates the card has no room for come back from the engine as problems: say how many and how much room they need, never drop them silently.
      const noRoomNow = (noRoom.get(cardId) ?? []).filter((n) => n.kind === "update" || options.extras !== false);
      const skippedNoSpace = { count: noRoomNow.length, bytes: noRoomNow.reduce((sum, n) => sum + n.bytes, 0) };
      if (updates.length === 0) {
        return { plan: { id: "none", kind: "update", items: [], bytesAdded: 0, bytesFreed: 0, freeAfterBytes: -1, refusals: [], warnings: [], changesCard: false, needsHelper: false, details: [] }, offers: [], skippedBig: big.size, skippedNoSpace };
      }
      // Updates and extra content go where the game already lives, so plan one group per storage.
      const card = await cardOf(cardId);
      const groups: Array<{ hash: string; packages: string[]; toSd: boolean }> = [];
      const views: RustInstallPlanView[] = [];
      const names = new Map<string, { name: string; iconUrl?: string; id?: string }>();
      const spaces: SpaceCheck[] = [];
      for (const toSd of [false, true]) {
        const ids = updates.map((u) => u.id).filter((id) => (found.get(id)?.storage === "sd") === toSd);
        if (ids.length === 0) continue;
        const picked = addGameNames({ foundIds: ids, storage: toSd ? "card" : "console" });
        picked.names.forEach((v, k) => names.set(k, v));
        const view = await call<RustInstallPlanView>("cmd_games_install_plan", { target: targetOf(cardId), packages: picked.packages, options: { to_sd: toSd } });
        views.push(view);
        groups.push({ hash: view.plan_hash, packages: picked.packages, toSd });
        const space = mapSpace(view, { names, freeBytes: null, storage: toSd ? "card" : "console" });
        if (space) spaces.push(space);
      }
      const merged: RustInstallPlanView = {
        packages: views.flatMap((v) => v.packages),
        installable: views.every((v) => v.installable),
        bytes_to_copy: views.reduce((sum, v) => sum + v.bytes_to_copy, 0),
        plan_hash: groups.map((g) => g.hash).join("+"),
      };
      const plan = await finishPlan(mapInstallPlan("update", merged, { names, freeBytes: card?.freeBytes ?? null }));
      // The check shown is the storage that does not fit, else the memory card's (the one the person sees).
      plan.space = spaces.find((x) => !x.fits) ?? spaces.find((x) => x.storage === "card") ?? spaces[0];
      registry.set(plan.id, { kind: "install", planKind: "update", groups, description: plan.items.map((i) => i.gameName).join(", "), bytes: plan.bytesAdded });
      return { plan, offers: all.map((u) => ({ gameId: found.get(u.id)?.applicationId ?? u.id, what: u.brings.join(", ") })), skippedBig: big.size, skippedNoSpace };
    },

    planRemove: (cardId, gameId, parts) => api.planRemoveMany(cardId, [{ gameId, parts }], { exportFirst: false }),

    async planRemoveMany(cardId, requested, options): Promise<Plan> {
      const games = await gamesOf(cardId);
      const items: Array<{ title_id: string; cascade: boolean }> = [];
      const shown: Array<{ titleId: string; name: string; iconUrl?: string; what: string; sizeBytes: number; archived?: boolean; partKind?: "extra" | "update" }> = [];
      for (const r of requested) {
        const game = games.find((g) => g.id === r.gameId);
        if (!game) return fail("not_found", `${r.gameId} is not on this card`);
        if (r.parts === "everything") {
          items.push({ title_id: game.id, cascade: true });
          // An archived game has no files: only the console's leftover entry goes.
          shown.push({ titleId: game.id, name: game.name, iconUrl: game.iconUrl, what: game.archived ? t("plan.what.leftover") : t("plan.what.everything"), sizeBytes: game.archived ? 0 : game.sizeBytes, ...(game.archived ? { archived: true } : {}) });
        } else {
          const leftover = r.parts === "archivedUpdate" || r.parts === "archivedExtras";
          const kind = r.parts === "update" || r.parts === "archivedUpdate" ? "update" : "extra";
          // Chosen extras only: each one is its own record, named in the plan so the review tells them apart.
          const wanted = r.titleIds ? new Set(r.titleIds.map((id) => id.toLowerCase())) : null;
          const extras = game.parts.filter((x) => x.kind === "extra");
          for (const p of game.parts.filter((x) => x.kind === kind && (!leftover || x.archived === true) && (!wanted || wanted.has(x.titleId.toLowerCase())))) {
            // An archived extra among the chosen ones is only the console's leftover entry: no files go.
            const entryOnly = leftover || (wanted !== null && p.archived === true);
            const what = entryOnly ? t("plan.what.leftoverPart") : kind === "update" ? t("plan.what.update") : wanted ? extraLine(p, extras.indexOf(p) + 1) : t("plan.what.extra");
            items.push({ title_id: p.titleId, cascade: false });
            shown.push({ titleId: p.titleId, name: game.name, iconUrl: game.iconUrl, what, sizeBytes: p.sizeBytes, partKind: kind, ...(entryOnly ? { archived: true } : {}) });
          }
        }
      }
      // There is nothing to copy when every game is archived (no files), so the copy option is ignored then.
      const allArchived = shown.length > 0 && shown.every((s) => s.archived === true);
      const exporting = options.exportFirst && Boolean(options.exportDir) && !allArchived;
      const engineOptions = { keep_tickets: true, ...(exporting ? { export_first: true, export_dir: options.exportDir } : {}) };
      const view = await call<RustBulkUninstallView>("cmd_games_uninstall_bulk_plan", { target: targetOf(cardId), items, options: engineOptions });
      const plan = await finishPlan(mapBulkUninstall(view, shown));
      // The plan hash is the confirmation of the build; the engine's own "can't be removed" notes block the button.
      if (!view.executable && plan.refusals.length === 0) plan.refusals.push({ code: "other", detail: t("remove.blocked") });
      registry.set(plan.id, { kind: "uninstall", hash: view.plan_hash, items, options: engineOptions, names: [...new Set(shown.map((x) => x.name))], description: plan.items.map((i) => i.gameName).join(", "), bytes: plan.bytesFreed });
      return plan;
    },

    async planMove(cardId, gameId, to): Promise<Plan> {
      const game = (await gamesOf(cardId)).find((g) => g.id === gameId);
      if (!game) return fail("not_found", `${gameId} is not on this card`);
      const dest = toNand(to);
      const view = await call<RustMovePlanView>("cmd_games_move_plan", { target: targetOf(cardId), titleId: game.id, to: dest });
      const card = await cardOf(cardId);
      const plan = await finishPlan(mapMovePlan(view, game, to, card?.freeBytes ?? null));
      registry.set(plan.id, { kind: "move", hash: view.plan_hash, titleId: game.id, to: dest, name: game.name, bytes: view.plan.bytes_to_copy });
      return plan;
    },

    async planMoveRepair(cardId, gameId): Promise<RepairPlan> {
      const game = (await gamesOf(cardId)).find((g) => g.id === gameId);
      const view = await call<RustRepairView>("cmd_games_move_repair_plan", { target: targetOf(cardId), titleId: gameId });
      const card = await cardOf(cardId);
      const repair = mapRepair(view, { id: gameId, name: game?.name ?? t("games.unnamed"), iconUrl: game?.iconUrl }, card?.freeBytes ?? null);
      for (const [i, choice] of repair.choices.entries()) {
        const raw = view.choices[i];
        registry.set(choice.plan.id, { kind: "repair", hash: raw.plan_hash, titleId: gameId, choice: raw.choice, to: toNand(choice.endsOn), name: repair.gameName });
      }
      return repair;
    },

    async runPlan(cardId, planId, onProgress): Promise<RunResult> {
      const entry = registry.get(planId);
      if (!entry) return fail("card_changed", "this plan is no longer current");
      return withProgress(onProgress, async (step) => {
        await requireHelper();
        if (entry.kind === "move") return runMove(cardId, planId, entry, step);
        if (entry.kind === "repair") return runRepair(cardId, planId, entry, step);
        if (entry.kind === "uninstall") return runRemoval(cardId, planId, entry, step);
        return runInstallLike(cardId, planId, entry, step);
      });
    },

    cancel: () => call<void>("cmd_games_cancel"),

    async spaceReport(cardId): Promise<SpaceReport> {
      const report = await healthOf(cardId);
      const games = await gamesOf(cardId);
      const card = await cardOf(cardId);
      return mapSpaceReport(report, new Map(games.map((g) => [g.id, g.name])), { total: card?.sizeBytes ?? 0, free: card?.freeBytes ?? null });
    },

    async cardHealth(cardId): Promise<HealthReport> {
      return mapHealth(await healthOf(cardId, true));
    },

    async checkGames(cardId, only, onProgress): Promise<GamesCheck> {
      // Reads every game file (minutes): it waits its turn behind other heavy work, and its bytes drive the shared progress panel.
      const listener: ProgressListener | undefined = onProgress ? (event) => onProgress(withCheckBytes(event)) : undefined;
      return withProgress(listener, () => serial(async () => mapGamesCheck(await call<RustGamesCheck>("cmd_games_check", { target: targetOf(cardId), ...(only && only.length > 0 ? { only } : {}) }))));
    },

    async planFix(cardId): Promise<Plan> {
      const view = await call<RustFixPlanView>("cmd_games_fix_plan", { target: targetOf(cardId) });
      const card = await cardOf(cardId);
      const plan = await finishPlan(mapFixPlan(view, card?.freeBytes ?? null));
      // Nothing to tidy: no plan to run (the screen says everything is tidy).
      if (view.fixable) registry.set(plan.id, { kind: "fix", hash: view.plan_hash, description: t("fix.item.all") });
      return plan;
    },

    async clonePlan(request, onProgress): Promise<ClonePlan> {
      // The plan reads the whole source card, so it waits its turn behind scans and builds (the engine allows one operation at a time).
      return withProgress(onProgress, () =>
        serial(async () => {
          try {
            return mapClonePlan(await invoke<RustClonePlan>("cmd_games_clone_plan", { request: toRustCloneRequest(request) }));
          } catch (raw) {
            throw new UiErrorException(mapCloneError(raw));
          }
        }),
      );
    },

    async firmwareStatus(cardId) {
      return call<{ installed: string | null }>("cmd_games_firmware_status", { target: targetOf(cardId) });
    },

    async planFirmware(cardId, folder, hardware) {
      return mapFirmwarePlan(await call<RustFirmwarePlan>("cmd_games_firmware_plan", { target: targetOf(cardId), firmwareDir: folder, hardware }));
    },

    careCards: () => call<CareCardsView>("cmd_care_cards"),

    careStatus(request, onProgress) {
      // The engine reads the card, then asks the online sources (only with `refresh`), and says so on games://progress as it goes.
      return withProgress(onProgress, () => call<CareStatusView>("cmd_care_status", { request: { card: request.card, refresh: request.refresh, deep: request.deep === true } }));
    },

    iconGet: (request) => call<IconView>("cmd_icon_get", { request }),

    carePlan(request, onProgress) {
      // Read-only. The engine reads the card and (with `refresh`) asks the online sources, then finds each download; progress on games://progress.
      return withProgress(onProgress, () => call<CarePlan>("cmd_care_plan", { request }));
    },

    careMakeCurrent(card, planHash, onProgress) {
      // The confirmed plan: prepare its files on this computer (cmd_care_build, confirm = plan_hash), then put them on the card through the journal
      // (cmd_care_apply, confirm = plan_hash) which also re-reads the card. The engine's own counts (files, items) ride on the step events.
      return withProgress(onProgress, async (step) => {
        step(0, 3, t("care.work.get"));
        await call("cmd_care_build", { request: { card, confirm: planHash } });
        step(1, 3, t("care.work.write"));
        const applied = await call<CareApplyView>("cmd_care_apply", { request: { card, confirm: planHash } });
        step(2, 3, t("care.work.checked"));
        return applied;
      });
    },

    careUndo(card, runId, onProgress) {
      return withProgress(onProgress, () => call<CareUndoView>("cmd_care_undo", { request: { card, confirm: runId } }));
    },

    careLeaveAlone(request, onProgress) {
      // Writes only the card's small install record, through the journaled writer (the old record is saved first, so Undo puts it back).
      return withProgress(onProgress, () => call<CareLeaveAloneView>("cmd_care_leave_alone", { request }));
    },

    careRuns: (card) => call<CareRuns>("cmd_care_runs", { request: { card } }),

    emummcBackups: (card) => call<EmummcBackups>("cmd_emummc_backups", { request: { card } }),

    emummcRestorePlan(card, image, onProgress) {
      // Read-only: a dry run. The engine compares the card's emuMMC partition with the image (minutes) and streams the bytes compared (done/total).
      return withProgress(onProgress, () => call<EmummcRestore>("cmd_emummc_restore", { request: { card, image, dry_run: true } }));
    },

    emummcBackupPlan: (card, reason) => call<EmummcBackupPlan>("cmd_emummc_backup_plan", { request: { card, ...(reason ? { reason } : {}) } }),

    emummcBackup(card, planHash, reason, onProgress) {
      // Reads the card, writes only on this computer: copied and hashed in one pass, renamed, recorded, then read back. Stages: backup_copy, backup_verify.
      return withProgress(onProgress, () => call<EmummcBackup>("cmd_emummc_backup", { request: { card, reason, confirm: planHash } }));
    },

    emummcBackupVerify: (image, onProgress) => withProgress(onProgress, () => call<EmummcBackupVerify>("cmd_emummc_backup_verify", { request: { image } })),

    emummcBackupRecord: (image, onProgress) => withProgress(onProgress, () => call<EmummcBackupRecord>("cmd_emummc_backup_record", { request: { image } })),

    emummcRestoreApply(card, image, planHash, confirmation, onProgress) {
      // The plan hash is the person's confirmation (and, for a backup that is not known to come from this card and console, the card's name typed and the
      // tick). The engine makes the plan again, builds the change, writes it through the card writer (safety copy first), reads every written area back
      // and compares it with the image; its stages arrive as compare, build, write and verify.
      return withProgress(onProgress, () => call<EmummcRestore>("cmd_emummc_restore", { request: { card, image, dry_run: false, confirm: planHash, ...(confirmation ? { confirm_name: confirmation.name, acknowledge_replace: confirmation.acknowledge } : {}) } }));
    },

    careVerify: (card, runId) => call<CareVerifyView>("cmd_care_verify", { request: { card, run: runId ?? null } }),

    bootMenuStatus: (card) => call<BootMenuStatus>("cmd_boot_menu_status", { request: { card } }),
    bootMenuPlan: (card, change) => call<BootPlan>("cmd_boot_menu_plan", { request: { card, ...change } }),
    bootMenuApply(card, planHash, onProgress) {
      // One command writes the file through the journal and reads it back; the engine's own steps ride on the progress events.
      return withProgress(onProgress, async (step) => {
        step(0, 3, t("boot.work.save"));
        const applied = await call<BootApplyView>("cmd_boot_menu_apply", { request: { card, confirm: planHash } });
        step(2, 3, t("boot.work.check"));
        return applied;
      });
    },
    bootMenuUndo: (card, runId, onProgress) => withProgress(onProgress, () => call<BootUndoView>("cmd_boot_menu_undo", { request: { card, confirm: runId } })),

    ownFilesStatus: (card) => call<OwnFilesView>("cmd_own_files_status", { request: { card } }),
    ownFilesPlan: (card, replaceDifferent) => call<OwnFilesView>("cmd_own_files_plan", { request: { card, replace_different: replaceDifferent === true } }),
    ownFilesApply: (card, planHash, onProgress) => withProgress(onProgress, () => call<OwnApplyView>("cmd_own_files_apply", { request: { card, confirm: planHash } })),
    ownFilesUndo: (card, runId, onProgress) => withProgress(onProgress, () => call<CareUndoView>("cmd_own_files_undo", { request: { card, confirm: runId } })),
    ownFilesSavePlan: (card) => call<OwnSaveView>("cmd_own_files_save_plan", { request: { card } }),
    ownFilesSave: (card, planHash) => call<OwnSaveView>("cmd_own_files_save", { request: { card, confirm: planHash } }),

    async listUndo(cardId): Promise<UndoEntry[]> {
      const journal = readJournal();
      const label = cardId.replace(/^card:/, "");
      const entries: UndoEntry[] = [];
      let verified = 0;
      const statusOf = async (path: string): Promise<UndoEntry["status"]> => {
        if (verified >= 10) return "ready";
        verified += 1;
        try {
          const v = await call<{ identity_matches: boolean; ready_to_apply: boolean; already_applied: boolean }>("cmd_games_delta_verify", { path, image: cardId });
          return v.already_applied ? "undone" : v.ready_to_apply ? "ready" : "blocked";
        } catch {
          return "ready";
        }
      };
      // Only changes that can still be put back are listed: installs, updates and fixes. A finished move or removal has no undo.
      for (const j of journal.filter((x) => x.cardId === cardId && !x.hidden)) {
        const first = j.undoFiles?.[j.undoFiles.length - 1];
        const status: UndoEntry["status"] = j.done ? "undone" : first ? await statusOf(first) : "ready";
        entries.push({ id: j.id, createdAt: j.at, description: j.description, sizeBytes: j.sizeBytes, canUndo: status === "ready", status });
      }
      const known = new Set(journal.flatMap((j) => j.undoFiles ?? []));
      const files = await call<RustUndoFile[]>("cmd_games_undo_files");
      for (const f of files) {
        if (!f.path || known.has(f.path) || f.info?.label?.toLowerCase() !== label.toLowerCase()) continue;
        const entry = undoEntryOf(f, await statusOf(f.path));
        if (entry) entries.push(entry);
      }
      return entries.sort((a, b) => b.createdAt - a.createdAt);
    },

    async undo(cardId, undoId, onProgress): Promise<RunResult> {
      const entry = readJournal().find((j) => j.id === undoId);
      return withProgress(onProgress, async (step) => {
        await requireHelper();
        return undoDeltas(cardId, entry, undoId, step);
      });
    },

    async listQueue(): Promise<QueueEntry[]> {
      const view = await call<RustQueueView>("cmd_queue_list");
      const names = new Map<string, string>();
      for (const games of gamesCache.values()) for (const g of games) names.set(g.id, g.name);
      return mapQueue(view, (id) => names.get(id.toLowerCase()));
    },

    async runQueue(onProgress): Promise<QueueOutcome> {
      return withProgress(onProgress, async (step) => {
        await requireHelper();
        step(0, 1, t("queue.running"));
        // The person pressed "Do these now" after reading the list: that is the yes the engine asks for.
        await serial(() => call("cmd_queue_run", { dryRun: false, apply: true, confirmed: true }));
        gamesCache.clear();
        healthCache.clear();
        const items = await api.listQueue();
        const attention = items.filter((i) => i.state === "attention" || i.state === "stopped").length;
        return { summary: attention === 0 ? t("queue.done") : t("queue.done.attention", { count: attention }), attention };
      });
    },

    clearQueue: () => call<number>("cmd_queue_clear", { all: false }),

    async helperStatus(): Promise<HelperStatus> {
      const s = await helperRaw();
      const status: HelperStatus = { platformSupported: s.platform_supported ?? true, installed: helperReady(s), setupCommand: s.setup_command ?? undefined };
      return s.helper_state === "needs_reinstall" ? { ...status, needsRefresh: true } : status;
    },

    appVersion,

    async checkAppUpdate(): Promise<AppUpdateInfo> {
      try {
        return mapAppUpdate(await invoke<RustUpdateInfo>("cmd_app_update_check"));
      } catch (raw) {
        // An older build has no such command: say so plainly. Any other failure (offline...) is a three-part message.
        if (commandMissing(raw)) return { state: "unavailable", currentVersion: await appVersion(), newer: false, hasChecksums: false, install: { kind: "portable", canUpdateItself: false } };
        throw new UiErrorException(mapUpdateError(raw));
      }
    },

    async applyAppUpdate(latest, onProgress): Promise<AppUpdateResult> {
      let stop: (() => void) | undefined;
      if (onProgress) {
        stop = await listen<{ stage?: string; message?: string; done?: number; total?: number }>(UPDATE_PROGRESS_EVENT, (event) => {
          const p = event.payload ?? {};
          onProgress({ stage: p.stage ?? "update", message: p.message ?? t("settings.updates.progress"), done: p.done ?? 0, total: p.total ?? 0 });
        }).catch(() => undefined);
      }
      try {
        const raw = await invoke<{ updated?: boolean; from?: string; to?: string; restart_required?: boolean; verify_hint?: string | null; previous_kept_as?: string | null }>("cmd_app_update_apply", { confirm: latest }).catch((e: unknown) => {
          throw new UiErrorException(mapUpdateError(e));
        });
        return { updated: raw.updated !== false, from: raw.from, to: raw.to, restartRequired: raw.restart_required !== false, verifyHint: raw.verify_hint ?? undefined, previousKeptAs: raw.previous_kept_as ?? undefined };
      } finally {
        stop?.();
      }
    },

    subscribeAppUpdate(listener) {
      let stop: (() => void) | undefined;
      let live = true;
      listen<RustUpdateInfo>(UPDATE_EVENT, (event) => listener(mapAppUpdate(event.payload))).then(
        (fn) => {
          if (live) stop = fn;
          else fn();
        },
        () => undefined,
      );
      return () => {
        live = false;
        stop?.();
      };
    },

    subscribeProgress(listener) {
      // The engine's own progress sentences, for reads that have no callback (the loading scenes show them).
      let stop: (() => void) | undefined;
      let live = true;
      listen<ProgressPayload>(PROGRESS_EVENT, (event) => {
        const p = event.payload;
        listener({ stage: p.stage, message: p.message, done: p.done ?? undefined, total: p.total ?? undefined, ...foundOf(p) });
      }).then(
        (fn) => {
          if (live) stop = fn;
          else fn();
        },
        () => undefined,
      );
      return () => {
        live = false;
        stop?.();
      };
    },

    subscribeCards(listener) {
      let last = "";
      const poll = () => {
        void api.listCards().then(
          (cards) => {
            const key = JSON.stringify(cards);
            if (key !== last) {
              last = key;
              listener(cards);
            }
          },
          () => undefined,
        );
      };
      // The list of attached cards is a quick look at the computer's disks (it reads no card). It pauses while the window is hidden and looks once when it is shown again.
      const timer = window.setInterval(() => {
        if (typeof document === "undefined" || !document.hidden) poll();
      }, 5000);
      const shown = () => {
        if (!document.hidden) poll();
      };
      if (typeof document !== "undefined") document.addEventListener("visibilitychange", shown);
      return () => {
        window.clearInterval(timer);
        if (typeof document !== "undefined") document.removeEventListener("visibilitychange", shown);
      };
    },
  };
  return api;
}
