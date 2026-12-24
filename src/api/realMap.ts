// ./src/api/realMap.ts
/**
 * Pure translators from the JSON the Rust commands return (docs/API_SURFACE.md) to the UI model in types.ts.
 * No invoke, no state: realApi.ts composes these with the commands, and the tests feed them literal JSON.
 * Every sentence a person can read comes from src/locales/en.json through t(); the only text passed through
 * from the engine is the card health findings (written for people, "shown as written") and the technical
 * lines under Details.
 */
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import type {
  Advice,
  CardGames,
  CardInfo,
  CardRole,
  FirmwarePlanSummary,
  Game,
  GamePart,
  FixKind,
  HealthFinding,
  HealthReport,
  Leftover,
  NamesDb,
  NamesDbResult,
  NamesDbUpdate,
  NameSource,
  OverallHealth,
  Plan,
  PlanItem,
  PlanRefusal,
  PlanWarning,
  Problem,
  QueueEntry,
  QueueState,
  RefusalCode,
  RemovalGame,
  RepairChoice,
  RepairPlan,
  ExportCheck,
  SpaceCheck,
  Severity,
  SpaceReport,
  SpaceSlice,
  StorageKind,
  UndoEntry,
} from "./types";

// ---- cards ------------------------------------------------------------------------------------

export interface RustCard {
  device: string;
  size_bytes: number;
  model?: string | null;
  role: string;
  /** File system size and free space of the mounted partitions; null (never 0) when not mounted. */
  total_bytes?: number | null;
  free_bytes?: number | null;
  partitions?: Array<{ label?: string | null; emummc_partition?: boolean }>;
  /** The engine's answer from the one main-card switch (`core/guard.rs`); absent means "not allowed" so an old engine stays safe. */
  app_may_write?: boolean;
}

/** The card id is the engine's target string `card:LABEL`; a card without a label cannot be targeted. */
export function mapCard(card: RustCard, extra: { health?: CardInfo["health"] } = {}): CardInfo {
  const roles: Record<string, CardRole> = { main_card: "memory_card", test_card: "test_card", rcm_loader: "rcm_loader", switch_card: "memory_card" };
  const role = roles[card.role] ?? "other";
  const label = card.partitions?.find((p) => p.label && !p.emummc_partition)?.label ?? card.partitions?.find((p) => p.label)?.label ?? null;
  const isMain = card.role === "main_card";
  const writable = (!isMain || card.app_may_write === true) && role !== "rcm_loader" && role !== "other" && label !== null;
  return {
    id: label ? `card:${label}` : card.device,
    label: label ?? card.model ?? card.device,
    role,
    sizeBytes: card.total_bytes ?? card.size_bytes,
    freeBytes: card.free_bytes ?? null,
    health: extra.health ?? "unknown",
    writable,
    reason: isMain && !writable ? "main" : role === "rcm_loader" ? "rcm" : writable ? undefined : "other",
    isMain,
  };
}

export const targetOf = (cardId: string) => ({ image: cardId });

// ---- installed games --------------------------------------------------------------------------

export interface RustRecord {
  title_id: string;
  /** The engine's flag: this record is hollow (no content, not in the content database). */
  archived?: boolean;
  version: number;
  kind: string;
  storage: string;
  in_content_db?: boolean | null;
  contents?: Array<{ size: number }>;
  ticket?: unknown;
}
export interface RustApp {
  application_id: string;
  records: RustRecord[];
  /** The engine's verdict: every record is hollow (no content, not in the content list). */
  archived?: boolean;
}
export interface RustMeta {
  name?: string | null;
  publisher?: string | null;
  display_version?: string | null;
  icon_path?: string | null;
  storage?: string | null;
  update_version?: number | null;
  dlc_count?: number;
  sizes?: { total?: number } | null;
  problem?: string | null;
  archived?: boolean;
  /** `control` or `console_cache` (an archived game's name, from what the console cached). */
  name_source?: string | null;
  /** `known`, or `not_known` when the card has the game's files but nothing could read its name (`name_reason` says why in plain words). */
  name_state?: string | null;
  name_reason?: string | null;
  /** `card` (the game's own control data) or `database` (a picture from the Game names database, only when the card had none). */
  icon_source?: string | null;
  /** Games read from the card's own files: `present`, `needs_newer_key` or `not_on_card`; with `base_reason` in plain words (what to do included). */
  base_state?: string | null;
  base_reason?: string | null;
}
/** One part (the base game, the update or one extra) as the engine describes it (`core::titlenames::PartRow`). */
export interface RustPartRow {
  title_id: string;
  kind: string;
  number?: number | null;
  ordinal?: number | null;
  id_index?: number | null;
  short_id?: string;
  version: number;
  release?: number | null;
  size_bytes: number;
  /** `installed`, `archived`, `not_listed` or `unknown`. */
  state: string;
  storage: string;
  has_ticket?: boolean;
  name?: string | null;
  /** `card`, `online` or `library` when `name` is set. */
  name_source?: string | null;
  label?: string;
}
export interface RustAppParts {
  base?: RustPartRow | null;
  update?: RustPartRow | null;
  extras?: RustPartRow[];
  other?: RustPartRow[];
}
/** The engine's `name_sources`: whether the optional online list was used, and what the library can name. */
export interface RustNameSources {
  online: { state: string; age_seconds?: number | null; titles_known: number; changed?: boolean };
  library_titles_named?: number;
}
export interface RustInstalled {
  firmware?: string | null;
  inventory: { apps: RustApp[] };
  meta?: Record<string, RustMeta>;
  /** Application id -> its parts (older engines send none: the parts are then read from the records). */
  parts?: Record<string, RustAppParts>;
  name_sources?: RustNameSources;
  /** What reading the games straight from the card's files found (only when they live in the console's own storage). */
  sysnand?: { readable?: boolean; base_not_readable?: string[]; base_not_on_card?: string[] } | null;
}

/** Update numbers are stored as `release << 16`; people see the release number. */
export const releaseNumber = (version: number): number => Math.floor(version / 65536);

const storageOf = (value: string): StorageKind => (value.includes("sd") ? "card" : "console");

/** "0100…A000": enough to tell archived games apart when the console's cache has no name for one. */
export const shortId = (id: string): string => `${id.slice(0, 4)}…${id.slice(-4).toUpperCase()}`;

function problemsOf(app: RustApp, baseUnreadable = false, baseNotOnCard = false): Problem[] {
  const out: Problem[] = [];
  // An archived game has nothing to be wrong: the console remembers it and its files are gone on purpose.
  if (app.archived) return out;
  // A game read from the card's own files whose main part needs a newer key file: said as that, never as "extra without its game".
  if (baseUnreadable) return [{ code: "base_unreadable" }];
  if (baseNotOnCard) return [{ code: "base_not_on_card" }];
  const base = app.records.some((r) => r.kind === "application");
  // A record the content database does not list and that has no content is an archived part (the console
  // would download it again), not a problem. One that has content but is not listed still is.
  if (app.records.some((r) => r.in_content_db === false && (r.contents ?? []).length > 0)) out.push({ code: "not_listed" });
  if (!base && app.records.length > 0) out.push({ code: "extra_without_game" });
  return out;
}

/** The engine's `emummc_games`: the games the card's emuMMC keeps in its own storage, in the shape of `installed_titles`. */
export interface RustEmummcGames {
  applicable?: boolean;
  readable?: boolean;
  firmware?: string | null;
  inventory: { apps: RustApp[] };
  meta?: Record<string, RustMeta>;
  parts?: Record<string, RustAppParts>;
  recorded_on_card?: number;
  why?: { what_happened: string; still_safe: string; what_to_do: string } | null;
}

/** The engine's `names_db_status` (the Game names database on this computer) as the screens use it. */
export interface RustNamesDb {
  state?: string;
  entries?: number;
  pictures_listed?: number;
  pictures_cached?: number;
  updated_at?: string | null;
  checked_at?: string | null;
  age_seconds?: number | null;
  download_size_hint_bytes?: number;
  keep_up_to_date?: boolean;
  fetch_pictures?: boolean;
  auto_check_due?: boolean;
  last_attempt_ok?: boolean | null;
}

export function mapNamesDb(raw: RustNamesDb | null | undefined): NamesDb {
  return {
    state: raw?.state === "ready" ? "ready" : "not_downloaded",
    entries: raw?.entries ?? 0,
    picturesListed: raw?.pictures_listed ?? 0,
    picturesCached: raw?.pictures_cached ?? 0,
    ...(raw?.updated_at ? { updatedAt: raw.updated_at } : {}),
    ...(raw?.checked_at ? { checkedAt: raw.checked_at } : {}),
    ...(raw?.age_seconds != null ? { ageDays: Math.floor(raw.age_seconds / 86_400) } : {}),
    downloadMegabytes: Math.round((raw?.download_size_hint_bytes ?? 26_000_000) / 1_000_000),
    keepUpToDate: raw?.keep_up_to_date ?? true,
    fetchPictures: raw?.fetch_pictures ?? false,
    autoCheckDue: raw?.auto_check_due ?? false,
    ...(raw?.last_attempt_ok != null ? { lastAttemptOk: raw.last_attempt_ok } : {}),
  };
}

const DB_RESULTS = new Set<string>(["downloaded", "updated", "up_to_date", "offline", "not_asked", "not_due"]);

/** The engine's `names_db_update` result. */
export function mapNamesDbUpdate(raw: { result?: string; titles_changed_by?: number; note?: string | null; status?: RustNamesDb } | null | undefined): NamesDbUpdate {
  const result = raw?.result && DB_RESULTS.has(raw.result) ? (raw.result as NamesDbResult) : "offline";
  return { result, changed: result === "downloaded" || result === "updated", ...(raw?.note ? { note: raw.note } : {}), status: mapNamesDb(raw?.status) };
}

const NAME_SOURCES = new Set<string>(["card", "online", "library"]);
const ICON_SOURCES = new Set<string>(["card", "database"]);

/** One engine part row as the screens use it. The numbers, names and states are the engine's: nothing is worked out here. */
export function mapPart(row: RustPartRow, appArchived: boolean): GamePart {
  const kind: GamePart["kind"] = row.kind === "patch" ? "update" : row.kind === "add-on" ? "extra" : "base";
  return {
    titleId: row.title_id,
    kind,
    version: row.version,
    displayVersion: kind === "update" ? String(row.release ?? releaseNumber(row.version)) : undefined,
    storage: storageOf(row.storage),
    sizeBytes: row.size_bytes,
    ...(row.name ? { name: row.name } : {}),
    ...(row.name && row.name_source && NAME_SOURCES.has(row.name_source) ? { nameSource: row.name_source as NameSource } : {}),
    ...(kind === "extra" && row.number != null ? { number: row.number } : {}),
    ...(row.short_id ? { shortId: row.short_id } : {}),
    ...(kind !== "base" ? { release: row.release ?? releaseNumber(row.version) } : {}),
    ...(!appArchived && row.state === "archived" ? { archived: true } : {}),
  };
}

export function mapApp(app: RustApp, meta: RustMeta | undefined | null, iconUrl?: string, rows?: RustAppParts | null, baseUnreadable = false, baseNotOnCard = false): Game {
  const fromEngine = rows ? [rows.base, rows.update, ...(rows.extras ?? []), ...(rows.other ?? [])].filter((r): r is RustPartRow => Boolean(r)) : null;
  const parts: GamePart[] = fromEngine
    ? fromEngine.map((r) => mapPart(r, app.archived === true))
    : app.records.map((r) => ({
        titleId: r.title_id,
        kind: r.kind === "patch" ? "update" : r.kind === "add-on" ? "extra" : "base",
        version: r.version,
        displayVersion: r.kind === "patch" ? String(releaseNumber(r.version)) : undefined,
        storage: storageOf(r.storage),
        sizeBytes: (r.contents ?? []).reduce((s, c) => s + c.size, 0),
        ...(!app.archived && r.in_content_db === false && (r.contents ?? []).length === 0 ? { archived: true } : {}),
      }));
  const storages = new Set(parts.map((p) => p.storage));
  const partsTotal = parts.reduce((s, p) => s + p.sizeBytes, 0);
  const archived = app.archived === true;
  return {
    id: app.application_id,
    // An archived game's name comes from the console's own cache; when that has none, a plain stand-in from its id.
    name: meta?.name ?? (archived ? t("games.archived.name", { id: shortId(app.application_id) }) : meta?.name_state === "not_known" ? t("games.nameUnknown", { id: shortId(app.application_id) }) : t("games.unnamed")),
    publisher: meta?.publisher ?? "",
    displayVersion: meta?.display_version ?? "",
    iconUrl,
    sizeBytes: meta?.sizes?.total ?? partsTotal,
    storage: storages.size > 1 ? "both" : (storages.values().next().value ?? "console"),
    parts,
    extraMissing: 0,
    problems: problemsOf(app, baseUnreadable, baseNotOnCard),
    ...(archived ? { archived: true } : {}),
    ...(iconUrl && meta?.icon_source && ICON_SOURCES.has(meta.icon_source) ? { iconSource: meta.icon_source as Game["iconSource"] } : {}),
    ...(meta?.name && meta.name_source ? { nameSource: meta.name_source === "online" ? ("online" as const) : meta.name_source === "library" ? ("library" as const) : ("card" as const) } : {}),
    ...(meta?.base_reason ? { baseReason: meta.base_reason } : {}),
    ...(meta?.name_state === "not_known" && !meta.name ? { nameKnown: false, ...(meta.name_reason ? { nameReason: meta.name_reason } : {}) } : {}),
  };
}

export function mapInstalled(view: RustInstalled, iconUrl: (path: string) => string | undefined = (p) => p): Game[] {
  return view.inventory.apps.map((app) => {
    const meta = view.meta?.[app.application_id];
    return mapApp(app, meta, meta?.icon_path ? iconUrl(meta.icon_path) : undefined, view.parts?.[app.application_id], view.sysnand?.base_not_readable?.includes(app.application_id) ?? false, view.sysnand?.base_not_on_card?.includes(app.application_id) ?? false);
  });
}

// ---- plan refusals and warnings -----------------------------------------------------------------

const REFUSALS: Record<string, RefusalCode> = {
  damaged_package: "damaged",
  personalized_ticket: "personal_ticket",
  unknown_ticket_format: "unknown_ticket",
  missing_keys: "missing_keys",
  missing_content: "missing_content",
  ticketless_encrypted: "missing_content",
  compressed_unsupported: "compressed",
  not_a_game: "not_a_game",
  already_installed: "already_installed",
  not_newer: "not_newer",
  no_space: "no_space",
  no_ticket_slot: "no_ticket_slot",
  empty: "empty",
  // uninstall and bulk
  export_no_space: "export_no_space",
  not_installed: "not_installed",
  sd_storage: "sd_unavailable",
  // move
  already_there: "already_there",
  unsupported_storage: "unsupported_storage",
};

export const refusalCode = (code: string): RefusalCode => REFUSALS[code] ?? "other";

export function mapRefusal(code: string, message: string, gameName?: string): PlanRefusal {
  return { code: refusalCode(code), gameName, detail: message };
}

export function mapWarning(text: string, gameName?: string): PlanWarning {
  const lower = text.toLowerCase();
  if (lower.includes("base game")) return { code: "no_base_game", gameName, detail: text };
  if (lower.includes("firmware")) return { code: "needs_newer_system", gameName, detail: text };
  if (lower.includes("free space") || lower.includes("space")) return { code: "space_unchecked", gameName, detail: text };
  return { code: "other", gameName, detail: text };
}

// ---- plans --------------------------------------------------------------------------------------

export interface RustInstallPlan {
  titles: Array<{ title_id: string; version: number; kind: string; action: string }>;
  refusals: Array<{ code: string; message: string; title_id?: string | null }>;
  warnings: string[];
  bytes_to_copy: number;
}
export interface RustSpace {
  needed_bytes: number;
  free_bytes: number | null;
  over_by_bytes: number;
  fits: boolean;
}
export interface RustInstallPlanView {
  packages: Array<{ package: string; shape: string; size_bytes?: number; needed_bytes?: number; plan: RustInstallPlan }>;
  installable: boolean;
  bytes_to_copy: number;
  space?: { nand: RustSpace; sd: RustSpace };
  refusals?: Array<{ code: string; message: string }>;
  /** Package paths to leave out so the rest fits, biggest first. */
  deselect_to_fit?: string[];
  plan_hash: string;
}
export interface RustUninstallGame {
  name?: string | null;
  storage: string;
  on_sd?: boolean;
  archived?: boolean;
  sizes: { total: number };
  frees_bytes: number;
}
export interface RustBulkUninstallView {
  items: Array<{
    title_id: string;
    cascade: boolean;
    plan: { refusals: Array<[string, string]>; warnings: string[]; archived?: boolean; steps?: Array<{ lab_verified: boolean }> };
    game?: RustUninstallGame | null;
    covered_by?: string | null;
  }>;
  executable: boolean;
  refusals: Array<{ title_id: string; code: string; message: string }>;
  export: { planned: boolean; dir?: string | null; needed_bytes: number; free_bytes: number | null; over_by_bytes: number };
  totals: { games: number; archived_games?: number; frees_bytes: number; sd_card_titles: number };
  plan_hash: string;
}
export interface RustMovePlanView {
  plan: {
    application_id?: string | null;
    to: string;
    records: Array<{ title_id: string; kind: string; from: string; bytes: number }>;
    steps: Array<{ kind: string; description: string; lab_verified: boolean }>;
    refusals: Array<[string, string]>;
    warnings: string[];
    bytes_to_copy: number;
    lab_verified: boolean;
  };
  plan_hash: string;
}

const kindWord = (kind: string): string => (kind === "patch" ? t("plan.what.update") : kind === "add-on" ? t("plan.what.extra") : t("plan.what.game"));

export function freeAfter(freeBytes: number | null, delta: number): number {
  return freeBytes === null ? -1 : freeBytes + delta;
}

export interface InstallPlanContext {
  /** Package path -> the name the person knows it by and the found id the screen can deselect. */
  names: Map<string, { name: string; iconUrl?: string; id?: string }>;
  freeBytes: number | null;
  /** Where the install goes: the check looks at that storage. */
  storage?: StorageKind;
}

/** The space check of an install plan: needed, free, over by, and what to leave out (biggest first). */
export function mapSpace(view: Pick<RustInstallPlanView, "space" | "packages" | "deselect_to_fit">, ctx: InstallPlanContext): SpaceCheck | undefined {
  const storage: StorageKind = ctx.storage ?? "card";
  const b = view.space?.[storage === "card" ? "sd" : "nand"];
  if (!b) return undefined;
  const sizes = new Map(view.packages.map((p) => [p.package, p.needed_bytes ?? p.size_bytes ?? p.plan.bytes_to_copy]));
  const suggestions = (view.deselect_to_fit ?? []).flatMap((path) => {
    const known = ctx.names.get(path);
    return known?.id ? [{ id: known.id, name: known.name, sizeBytes: sizes.get(path) ?? 0 }] : [];
  });
  // Unknown free space never refuses and shows no bar.
  const fits = b.free_bytes === null ? true : b.fits;
  return { storage, neededBytes: b.needed_bytes, freeBytes: b.free_bytes, overByBytes: fits ? 0 : b.over_by_bytes, fits, suggestions };
}

export function mapInstallPlan(kind: Plan["kind"], view: RustInstallPlanView, ctx: InstallPlanContext): Plan {
  const items = view.packages.map((p) => {
    const known = ctx.names.get(p.package);
    const kinds = [...new Set(p.plan.titles.filter((x) => x.action !== "skip").map((x) => kindWord(x.kind)))];
    return { gameName: known?.name ?? t("games.unnamed"), iconUrl: known?.iconUrl, what: kinds.join(", ") || t("plan.what.game"), sizeBytes: p.needed_bytes ?? p.plan.bytes_to_copy };
  });
  const space = mapSpace(view, ctx);
  // Refusals of the whole selection (for example "everything together does not fit") come first.
  const refusals = [
    ...(view.refusals ?? []).map((r) => mapRefusal(r.code, r.message)),
    ...view.packages.flatMap((p) => p.plan.refusals.map((r) => mapRefusal(r.code, r.message, ctx.names.get(p.package)?.name))),
  ];
  // "The game itself is not on the card" is true of an update planned on its own and false when the same plan adds the game: the warning is dropped then.
  const addsBase = new Set(view.packages.filter((p) => p.plan.titles.some((x) => x.kind === "application" && x.action !== "skip")).map((p) => ctx.names.get(p.package)?.name));
  const warnings = view.packages
    .flatMap((p) => p.plan.warnings.map((w) => mapWarning(w, ctx.names.get(p.package)?.name)))
    .filter((w) => !(w.code === "no_base_game" && w.gameName !== undefined && addsBase.has(w.gameName)));
  return {
    id: view.plan_hash,
    kind,
    items,
    bytesAdded: view.bytes_to_copy,
    bytesFreed: 0,
    freeAfterBytes: space && space.freeBytes !== null ? space.freeBytes - space.neededBytes : freeAfter(ctx.freeBytes, -view.bytes_to_copy),
    refusals,
    warnings,
    changesCard: true,
    needsHelper: false,
    details: view.packages.map((p) => `${p.package} (${p.shape}): ${p.plan.titles.length} title(s)`),
    space,
  };
}

/** A removal: every game by name with what it frees, per-title refusals in plain words, and the export folder check. */
export function mapBulkUninstall(
  view: RustBulkUninstallView,
  requested: Array<{ titleId: string; name: string; iconUrl?: string; what: string; sizeBytes: number; archived?: boolean; partKind?: "extra" | "update" }>,
): Plan {
  const byTitle = new Map(requested.map((r) => [r.titleId.toLowerCase(), r]));
  const games: RemovalGame[] = view.items
    .filter((i) => !i.covered_by)
    .map((i) => {
      const r = byTitle.get(i.title_id.toLowerCase());
      const whole = i.plan.archived === true || i.game?.archived === true;
      const archived = whole || r?.archived === true;
      return {
        name: i.game?.name ?? r?.name ?? t("games.unnamed"),
        iconUrl: r?.iconUrl,
        what: whole ? t("plan.what.leftover") : (r?.what ?? t("plan.what.everything")),
        sizeBytes: archived ? 0 : (i.game?.sizes.total ?? r?.sizeBytes ?? 0),
        freesBytes: i.game?.frees_bytes ?? 0,
        ...(archived ? { archived: true } : {}),
        ...(!whole && r?.partKind ? { partKind: r.partKind } : {}),
      };
    });
  const refusals = view.refusals.map((r) => {
    const named = r.title_id ? byTitle.get(r.title_id.toLowerCase())?.name : undefined;
    // An empty title id is a problem of the whole request: the NSP copies do not fit in their folder.
    const code = !r.title_id && r.code === "no_space" ? "export_no_space" : r.code;
    return mapRefusal(code, r.message, named);
  });
  const itemRefusals = view.items.flatMap((i) => (i.plan.refusals ?? []).map(([code, message]) => mapRefusal(code, message, byTitle.get(i.title_id.toLowerCase())?.name)));
  for (const r of itemRefusals) if (!refusals.some((x) => x.code === r.code && x.gameName === r.gameName)) refusals.push(r);
  // A step no console lab has confirmed is not run by the engine: say so before the person presses the button.
  for (const i of view.items) {
    if (i.covered_by || i.plan.archived || !(i.plan.steps ?? []).some((s) => !s.lab_verified)) continue;
    const name = byTitle.get(i.title_id.toLowerCase())?.name;
    if (!refusals.some((x) => x.code === "unproven" && x.gameName === name)) refusals.push({ code: "unproven", gameName: name });
  }
  const warnings = view.items.flatMap((i) => (i.plan.warnings ?? []).map((w) => mapWarning(w, byTitle.get(i.title_id.toLowerCase())?.name)));
  const exp: ExportCheck | undefined = view.export.planned
    ? { planned: true, dir: view.export.dir ?? undefined, neededBytes: view.export.needed_bytes, freeBytes: view.export.free_bytes, overByBytes: view.export.over_by_bytes, fits: view.export.free_bytes === null || view.export.over_by_bytes === 0 }
    : undefined;
  return {
    id: view.plan_hash,
    kind: "remove",
    items: games.map((g) => ({ gameName: g.name, iconUrl: g.iconUrl, what: g.what, sizeBytes: g.sizeBytes })),
    bytesAdded: 0,
    bytesFreed: view.totals.frees_bytes,
    freeAfterBytes: -1,
    refusals,
    warnings,
    changesCard: true,
    needsHelper: false,
    details: view.items.map((i) => `remove ${i.title_id}${i.covered_by ? " (covered)" : ""}`),
    removal: { games, export: exp },
  };
}

export function mapMovePlan(view: RustMovePlanView, game: { name: string; iconUrl?: string }, to: StorageKind, cardFreeBytes: number | null): Plan {
  const p = view.plan;
  const refusals = p.refusals.map(([code, message]) => mapRefusal(code, message, game.name));
  const warnings = p.warnings.map((w) => mapWarning(w, game.name));
  if (!p.lab_verified) warnings.push({ code: "untested", gameName: game.name });
  const moveWord = to === "card" ? t("drawer.action.moveToCard") : t("drawer.action.moveToConsole");
  return {
    id: view.plan_hash,
    kind: "move",
    items: [{ gameName: game.name, iconUrl: game.iconUrl, what: moveWord, sizeBytes: p.bytes_to_copy }],
    bytesAdded: 0,
    bytesFreed: 0,
    // The card's free space after the move: less when the game goes onto it, more when it leaves (the engine refuses when it cannot fit).
    freeAfterBytes: freeAfter(cardFreeBytes, to === "card" ? -p.bytes_to_copy : p.bytes_to_copy),
    refusals,
    warnings,
    changesCard: true,
    needsHelper: false,
    details: [`move to ${p.to}: ${p.records.length} record(s), ${p.bytes_to_copy} bytes`, ...p.steps.map((s) => `${s.kind}: ${s.description}${s.lab_verified ? "" : " (not lab verified)"}`)],
    steps: moveSteps(to),
  };
}

/** The engine's answer for a half-done move (`cmd_games_move_repair_plan`): the two ways out, each with its own plan hash. */
export interface RustRepairView {
  application_id: string;
  evidence?: string[];
  recorded_on: string;
  choices: Array<{
    choice: string;
    ends_on: string;
    to: string;
    summary: string;
    plan_hash: string;
    repair?: { steps?: Array<{ kind?: string; description?: string; lab_verified?: boolean }>; notes?: string[]; bytes_involved?: number; safe?: boolean };
  }>;
  note?: string;
}

const STORAGE_OF: Record<string, StorageKind> = { "console storage": "console", "memory card": "card" };

/** Each choice becomes an ordinary review (so the usual PlanReview, progress and verify steps apply); the person picks one first. */
export function mapRepair(view: RustRepairView, game: { id: string; name: string; iconUrl?: string }, cardFreeBytes: number | null): RepairPlan {
  const choices: RepairChoice[] = view.choices.map((c) => {
    const endsOn: StorageKind = STORAGE_OF[c.ends_on] ?? (c.to === "sd" ? "card" : "console");
    const finishes = c.choice.startsWith("finish");
    const bytes = c.repair?.bytes_involved ?? 0;
    const label = t(`repair.choice.${c.choice}` as StringKey);
    return {
      id: c.choice,
      endsOn,
      finishes,
      engineSummary: c.summary,
      plan: {
        id: c.plan_hash,
        kind: "move",
        items: [{ gameName: game.name, iconUrl: game.iconUrl, what: label, sizeBytes: bytes }],
        bytesAdded: 0,
        bytesFreed: 0,
        freeAfterBytes: freeAfter(cardFreeBytes, 0),
        refusals: [],
        warnings: (c.repair?.notes ?? []).map((n) => mapWarning(n, game.name)),
        changesCard: true,
        needsHelper: false,
        details: [c.summary, ...(c.repair?.steps ?? []).map((st) => `${st.kind ?? "step"}: ${st.description ?? ""}${st.lab_verified === false ? " (not lab verified)" : ""}`), ...(view.evidence ?? [])],
        steps: finishes ? moveSteps(endsOn) : [t("repair.step.keep"), t("move.step.permission"), t("move.step.tidy"), t("move.step.check")],
      },
    };
  });
  return { gameId: game.id, gameName: game.name, iconUrl: game.iconUrl, recordedOn: STORAGE_OF[view.recorded_on] ?? "console", evidence: view.evidence ?? [], note: view.note ?? undefined, choices };
}

/** What a move does, in four plain steps (shown before it starts and used as the progress sentences). */
export function moveSteps(to: StorageKind): string[] {
  return [
    t(to === "card" ? "move.step.copy.card" : "move.step.copy.console"),
    t("move.step.permission"),
    t("move.step.tidy"),
    t("move.step.check"),
  ];
}

// ---- card health --------------------------------------------------------------------------------

export interface RustFinding {
  code: string;
  severity: string;
  title: string;
  what_happened: string;
  still_safe: string;
  what_to_do: string;
  details?: string[];
  bytes?: number | null;
  safe_fix?: boolean;
  /** The real count when `details` is only a sample (the engine caps it at 20). */
  count?: number;
  /** How many of them the safe clean-up removes. */
  fix_count?: number;
  /** Which fix the finding offers: `console_tidy`, `card_tidy`, `static_patches` or `archived_entries`. */
  fix_kind?: string;
  /** `archived_entries`: the application ids of the leftover entries. */
  fix_ids?: string[];
}
export interface RustHealth {
  overall: string;
  headline: string;
  findings: RustFinding[];
  /** The tidy-up numbers counted once for every screen. */
  tidy?: { empty_folders_found: number; empty_folders_removable: number; empty_folders_removable_on_card?: number; archive_markers: number };
  storage?: Array<{ storage: string; total_bytes: number | null; free_bytes: number | null; games_bytes: number }>;
  safe_fixes?: { archive_bits?: string[]; empty_hash_folders?: string[] };
  space_map?: Array<{ application_id: string; storage: string; total_bytes: number; last_played?: number }>;
  suggestions?: Array<{ kind: string; bytes_freed: number; application_id?: string | null; title_ids?: string[] }>;
  not_checked?: string[];
  /** The checks that could not run, in three plain parts (never findings). */
  unchecked?: Array<{ code: string; title: string; what_happened: string; still_safe: string; what_to_do: string }>;
  /** Where the card's games live and what the app may do with them. */
  games?: RustGamesFacts | null;
  /** One entry per game whose move was left half done (the engine's own list: no parsing of detail lines). */
  repairs?: Array<{ application_id: string }>;
}

export const SAFE_FIX_ID = "safe-fixes";

const FIX_KINDS: Record<string, FixKind> = { console_tidy: "console_tidy", card_tidy: "card_tidy", static_patches: "static_patches", archived_entries: "archived_entries" };

/** The fix a finding offers: the engine's own `fix_kind`; an engine that only says `safe_fix` offers the console clean-up it always had. A kind this app does not know offers nothing (never a guess). */
function fixKindOf(f: RustFinding): FixKind | undefined {
  if (f.fix_kind) return FIX_KINDS[f.fix_kind];
  return f.safe_fix ? "console_tidy" : undefined;
}

const SEVERITIES: Record<string, Severity> = { good: "ok", info: "info", advice: "advice", warning: "warning", problem: "problem" };
const OVERALL: Record<string, OverallHealth> = { good: "good", needs_attention: "attention", problem: "problem", not_checked: "not_checked" };

export function mapFinding(f: RustFinding, index: number, repairs: Array<{ application_id: string }> = []): HealthFinding {
  const fixKind = fixKindOf(f);
  return {
    repairGameIds: f.code === "half_moved_game" ? [...new Set(repairs.map((r) => r.application_id))] : undefined,
    id: `${f.code}:${index}`,
    code: f.code,
    severity: SEVERITIES[f.severity] ?? "info",
    // The engine's own count; the length of the sample is only a fallback for an engine that does not send one.
    count: f.count ?? (f.details?.length || undefined),
    fixCount: f.fix_count,
    title: f.title,
    whatHappened: f.what_happened,
    stillSafe: f.still_safe,
    whatToDo: f.what_to_do,
    details: f.details ?? [],
    bytes: f.bytes ?? undefined,
    safeFix: f.safe_fix ?? false,
    // One plan covers every safe clean-up (cmd_games_fix_plan), so every such finding offers the same fix.
    fixId: f.safe_fix && fixKind === "console_tidy" ? SAFE_FIX_ID : undefined,
    fixKind,
    fixIds: f.fix_ids && f.fix_ids.length > 0 ? [...f.fix_ids] : undefined,
  };
}

export function mapHealth(report: RustHealth): HealthReport {
  return {
    overall: OVERALL[report.overall] ?? "attention",
    headline: report.headline,
    findings: report.findings.map((f, i) => mapFinding(f, i, report.repairs)),
    tidy: report.tidy ? { emptyFoldersFound: report.tidy.empty_folders_found, emptyFoldersRemovable: report.tidy.empty_folders_removable, emptyFoldersRemovableOnCard: report.tidy.empty_folders_removable_on_card ?? 0, archiveMarkers: report.tidy.archive_markers } : undefined,
    notChecked: report.not_checked ?? [],
    unchecked: (report.unchecked ?? []).map((u, i) => ({ id: `${u.code}:${i}`, code: u.code, title: u.title, whatHappened: u.what_happened, stillSafe: u.still_safe, whatToDo: u.what_to_do })),
  };
}

/** The engine's games facts (`core::cardgames`) as the screens use them. */
export interface RustGamesFacts {
  home: string;
  can_list: boolean;
  can_change: boolean;
  can_install: boolean;
  emummc_usable: boolean;
  sysnand_files: number;
  sysnand_bytes: number;
  why?: { what_happened: string; still_safe: string; what_to_do: string } | null;
}

const HOMES = new Set<string>(["emummc", "sysnand", "unknown"]);
const KEY_SOURCES = new Set<string>(["card_file", "workspace", "environment", "home_folder"]);

export function mapCardGames(games: RustGamesFacts | null | undefined, keys: { keys_source?: string | null; console_fingerprint?: string | null } = {}): CardGames {
  const home = games && HOMES.has(games.home) ? (games.home as CardGames["home"]) : "emummc";
  return {
    home,
    // An engine without these facts is an older one: nothing is hidden from the person, and the engine refuses what it cannot do.
    canList: games?.can_list ?? true,
    canChange: games?.can_change ?? true,
    canInstall: games?.can_install ?? true,
    emummcUsable: games?.emummc_usable ?? true,
    why: games?.why ? { whatHappened: games.why.what_happened, stillSafe: games.why.still_safe, whatToDo: games.why.what_to_do } : null,
    sysnandFiles: games?.sysnand_files ?? 0,
    sysnandBytes: games?.sysnand_bytes ?? 0,
    keysSource: keys.keys_source && KEY_SOURCES.has(keys.keys_source) ? (keys.keys_source as CardGames["keysSource"]) : null,
    consoleFingerprint: keys.console_fingerprint ?? null,
  };
}

/** The "memory card" line of the health storage list, when the engine measured it. */
export function cardSpace(report: RustHealth): { total: number | null; free: number | null } {
  const entry = report.storage?.find((s) => s.storage === "memory card");
  return { total: entry?.total_bytes ?? null, free: entry?.free_bytes ?? null };
}

const SPACE_STORAGE: Record<string, SpaceSlice["storage"]> = { "console storage": "console", "memory card": "card", both: "both" };

/** The Make room screen is built from the same health report: space map, leftovers and suggestions. */
export function mapSpaceReport(report: RustHealth, names: Map<string, string>, fallback: { total: number; free: number | null }): SpaceReport {
  const space = cardSpace(report);
  const slices: SpaceSlice[] = (report.space_map ?? [])
    .map((e) => ({ gameId: e.application_id, name: names.get(e.application_id) ?? t("games.unnamed"), sizeBytes: e.total_bytes, storage: SPACE_STORAGE[e.storage] ?? "card", lastPlayed: e.last_played ? e.last_played : undefined }))
    .sort((a, b) => b.sizeBytes - a.sizeBytes);
  const findings = new Map(report.findings.map((f) => [f.code, f]));
  const leftovers: Leftover[] = [];
  // The engine's own counts (a finding's `details` is only a capped sample: its length is never a count).
  const countOf = (f: RustFinding) => f.count ?? f.details?.length ?? 0;
  const tidyNumbers = {
    found: report.tidy?.empty_folders_found ?? report.findings.filter((f) => f.code === "empty_folders").reduce((n, f) => n + countOf(f), 0),
    removable: report.tidy?.empty_folders_removable ?? report.safe_fixes?.empty_hash_folders?.length ?? 0,
    markers: report.tidy?.archive_markers ?? report.safe_fixes?.archive_bits?.length ?? 0,
    onCard: report.tidy?.empty_folders_removable_on_card ?? 0,
  };
  const left = findings.get("leftover_files");
  if (left) leftovers.push({ id: "leftover_files", kind: "unused_content", sizeBytes: left.bytes ?? 0, count: countOf(left) });
  if (tidyNumbers.found > 0) leftovers.push({ id: "empty_folders", kind: "empty_folders", sizeBytes: 0, count: tidyNumbers.found, removable: tidyNumbers.removable, removableOnCard: tidyNumbers.onCard, fixId: tidyNumbers.removable > 0 ? SAFE_FIX_ID : undefined });
  const dupes = findings.get("duplicate_content");
  if (dupes) leftovers.push({ id: "duplicate_content", kind: "duplicate_content", sizeBytes: dupes.bytes ?? 0, count: countOf(dupes) });
  const broken = findings.get("broken_games");
  if (broken) leftovers.push({ id: "broken_games", kind: "broken_record", sizeBytes: 0, count: countOf(broken) });

  const advice: Advice[] = [];
  const bigSuggestions = (report.suggestions ?? []).filter((s) => ["never_played_with_copy", "never_played", "large_old"].includes(s.kind) && s.application_id);
  if (bigSuggestions.length > 0) advice.push({ id: "big_unplayed", kind: "big_unplayed", gameIds: [...new Set(bigSuggestions.map((s) => s.application_id as string))], savesBytes: bigSuggestions.reduce((sum, s) => sum + s.bytes_freed, 0) });
  const dupSuggestion = (report.suggestions ?? []).find((s) => s.kind === "duplicate_content");
  if (dupSuggestion) advice.push({ id: "duplicate", kind: "duplicate", gameIds: [], savesBytes: dupSuggestion.bytes_freed });
  const leftSuggestion = (report.suggestions ?? []).find((s) => s.kind === "leftover_files");
  // Unused files are listed but not removed automatically; only the safe clean-ups (folders) are one click.
  if (leftSuggestion) advice.push({ id: "leftovers", kind: "leftovers", gameIds: [], savesBytes: leftSuggestion.bytes_freed });
  // The one-click tidy: empty folders and folder markers, each counted on its own (they are different things).
  if (tidyNumbers.removable + tidyNumbers.markers > 0) advice.push({ id: "folders", kind: "folders", gameIds: [], savesBytes: 0, folders: tidyNumbers.removable, markers: tidyNumbers.markers, fixId: SAFE_FIX_ID });
  return { totalBytes: space.total ?? fallback.total, freeBytes: space.free ?? fallback.free ?? 0, slices, leftovers, advice };
}

// ---- safe fixes ---------------------------------------------------------------------------------

export interface RustFixPlanView {
  safe_fixes: { archive_bits: string[]; empty_hash_folders: string[] };
  archive_bits: number;
  empty_folders: number;
  fixable: boolean;
  plan_hash: string;
}

/** "Tidy your card": the plan is a list of what gets tidied, never a game. */
export function mapFixPlan(view: RustFixPlanView, freeBytes: number | null): Plan {
  const items: PlanItem[] = [];
  if (view.archive_bits > 0) items.push({ gameName: t("fix.item.archive_bits"), what: t("fix.what.count", { count: view.archive_bits }), sizeBytes: 0 });
  if (view.empty_folders > 0) items.push({ gameName: t("fix.item.empty_folders"), what: t("fix.what.count", { count: view.empty_folders }), sizeBytes: 0 });
  return {
    id: view.plan_hash,
    kind: "fix",
    items,
    bytesAdded: 0,
    bytesFreed: 0,
    freeAfterBytes: freeAfter(freeBytes, 0),
    refusals: [],
    warnings: [],
    changesCard: view.fixable,
    needsHelper: false,
    details: [...view.safe_fixes.archive_bits.map((p) => `archive bit: ${p}`), ...view.safe_fixes.empty_hash_folders.map((p) => `empty folder: ${p}`)],
  };
}

// ---- the waiting list ---------------------------------------------------------------------------

export interface RustQueueItem {
  id: number;
  operation: { kind: string; package?: string; title_id?: string; to?: string };
  target: { image?: string };
  state: { state: string };
  attempts: number;
  note?: string | null;
}
export interface RustQueueView {
  queue: { items: RustQueueItem[] };
  state_text?: Record<string, string>;
}

const QUEUE_STATES: Record<string, QueueState> = { pending: "waiting", running: "working", ready_to_apply: "ready", finishing: "finishing", done: "done", failed: "attention", cancelled: "stopped" };

const baseName = (path: string): string => (path.split(/[\\/]/).filter(Boolean).pop() ?? path).replace(/\.[^.]+$/, "");

export function mapQueue(view: RustQueueView, nameOf: (titleId: string) => string | undefined): QueueEntry[] {
  return view.queue.items.map((item) => {
    const op = item.operation;
    const game = op.title_id ? (nameOf(op.title_id) ?? t("queue.aGame")) : "";
    const what = op.kind === "install" ? t("queue.what.install", { name: baseName(op.package ?? "") }) : op.kind === "uninstall" ? t("queue.what.uninstall", { name: game }) : t(op.to === "sd" ? "queue.what.move.card" : "queue.what.move.console", { name: game });
    const text = view.state_text?.[String(item.id)] ?? "";
    let state = QUEUE_STATES[item.state.state] ?? "waiting";
    // The engine also reports "needs attention: ..." in its words, whatever the stored state is.
    if (text.startsWith("needs attention") && state !== "done") state = "attention";
    return { id: item.id, what, cardLabel: (item.target.image ?? "").replace(/^card:/, ""), state, note: item.note ?? (text.startsWith("needs attention") ? text : undefined), attempts: item.attempts };
  });
}

// ---- firmware -----------------------------------------------------------------------------------

export interface RustFirmwarePlan {
  nca_to_add: number;
  bytes_to_add: number;
  nca_to_remove: number;
  database_fits_one_block?: boolean;
  content_referenced_but_missing?: string[];
  damaged_package_files?: string[];
  corrupt_nca_in_image_to_replace?: string[];
}

export function mapFirmwarePlan(plan: RustFirmwarePlan): FirmwarePlanSummary {
  const problems: string[] = [];
  const damaged = plan.damaged_package_files?.length ?? 0;
  const missing = plan.content_referenced_but_missing?.length ?? 0;
  const corrupt = plan.corrupt_nca_in_image_to_replace?.length ?? 0;
  if (damaged > 0) problems.push(t("firmware.problem.damaged", { count: damaged }));
  if (missing > 0) problems.push(t("firmware.problem.missing", { count: missing }));
  if (corrupt > 0) problems.push(t("firmware.problem.corrupt", { count: corrupt }));
  if (plan.database_fits_one_block === false) problems.push(t("firmware.problem.database"));
  return { filesToAdd: plan.nca_to_add, bytesToAdd: plan.bytes_to_add, filesToRemove: plan.nca_to_remove, problems };
}

// ---- undo ---------------------------------------------------------------------------------------

export interface RustUndoFile {
  path?: string | null;
  exists: boolean;
  delta_id?: string | null;
  info?: { description: string; created: number; label?: string | null; bytes: number; purpose?: "emummc_system_software" | "emummc_restore" | null; version?: string | null } | null;
}

export function undoEntryOf(file: RustUndoFile, status: UndoEntry["status"]): UndoEntry | null {
  if (!file.path || !file.exists) return null;
  return {
    id: file.path,
    createdAt: file.info?.created ?? 0,
    // The emuMMC changes this app makes are named by what they were (the engine says which); anything else keeps the plain generic line.
    description: file.info?.purpose === "emummc_system_software" ? t("undo.entry.emummc.system", { version: file.info.version ?? "" }) : file.info?.purpose === "emummc_restore" ? t("undo.entry.emummc.restore") : t("undo.entry.other"),
    sizeBytes: file.info?.bytes ?? 0,
    canUndo: status === "ready",
    status,
  };
}
