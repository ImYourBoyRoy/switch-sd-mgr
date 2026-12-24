// ./src/api/libraryMap.ts
/**
 * The engine's game library JSON (docs/API_SURFACE.md "Game library": `library_folders`, `library_list`, `library_game`, `library_select`
 * and the scan's progress events) as the shapes the screens use. Pure functions, tested without Tauri. Nothing is worked out here: names,
 * versions, tags, counts, groups and sizes are the engine's (core/gamelibrary.rs); this only renames fields and fills safe defaults.
 */
import { t } from "../i18n";
import type {
  Discovery,
  FolderPurpose,
  FolderState,
  JobProgress,
  LibraryCardState,
  FolderContentFilter,
  FolderContentKind,
  FolderContentReason,
  FolderContents,
  LibraryCounts,
  LibraryFile,
  LibraryFilterId,
  LibraryFolder,
  LibraryFolders,
  LibraryGame,
  LibraryGameDetail,
  LibraryList,
  LibraryPart,
  LibraryScanSummary,
  LibrarySelection,
  LibraryTag,
  LibraryVersion,
  NameSource,
  PartKind,
} from "./types";

export interface RustFolder {
  label: string;
  path: string;
  purpose?: string;
  enabled: boolean;
  priority: number;
  state: string;
  reachable?: boolean | null;
  last_scan?: number | null;
  counts?: { files?: number; games?: number; updates?: number; extras?: number; damaged?: number };
  size_bytes?: number;
  free_bytes?: number | null;
  total_bytes?: number | null;
  changed?: boolean | null;
}

export interface RustContentRow {
  path: string;
  relative: string;
  file: string;
  dir: string;
  kind: string;
  application_id?: string | null;
  title_id?: string | null;
  version?: number | null;
  version_label?: string | null;
  name?: string | null;
  label: string;
  part_name?: string | null;
  size_bytes: number;
  file_size_bytes: number;
  titles_in_file: number;
  compressed?: boolean;
  damaged?: boolean;
  reason?: string | null;
  problem?: string | null;
}

export interface RustContents {
  folder: RustFolder;
  counts?: { rows?: number; files?: number; games?: number; updates?: number; extras?: number; unrecognised?: number; damaged?: number };
  size_bytes: number;
  matched: number;
  matched_bytes: number;
  offset: number;
  limit: number;
  rows: RustContentRow[];
}

export interface RustVersion {
  version: number;
  release?: number | null;
  display?: string | null;
}

export interface RustCardState {
  on_card: boolean;
  base_version?: number | null;
  update_version?: number | null;
  extras: number;
  new_to_card: boolean;
  update_ready: boolean;
  extras_to_add: number;
  library_missing_update: boolean;
  extras_only_on_card: number;
  cant_add?: string | null;
  add_title_ids?: string[];
  add_bytes?: number;
}

export interface RustGameRow {
  id: string;
  name?: string | null;
  name_source?: string;
  label: string;
  publisher?: string;
  icon?: string | null;
  base?: RustVersion | null;
  update?: RustVersion | null;
  extras?: { have: number; known: number };
  size_bytes: number;
  folders?: string[];
  files?: number;
  tags?: string[];
  group?: string;
  card?: RustCardState | null;
}

export interface RustList {
  total: number;
  matched: number;
  rows: RustGameRow[];
  counts?: Partial<Record<LibraryFilterId | "all", number>>;
  groups?: Array<{ key: string; count: number; start: number }>;
  folders?: Array<{ label: string; games: number }>;
  packages?: number;
  names_pending?: number;
  card?: string | null;
}

export interface RustPart {
  title_id: string;
  kind: string;
  number?: number | null;
  short_id: string;
  version: number;
  release?: number | null;
  size_bytes: number;
  name?: string | null;
  name_source?: string | null;
  label: string;
  in_library: boolean;
  folder?: string | null;
  file?: string | null;
  compressed?: boolean;
  damaged?: boolean;
  on_card?: boolean | null;
  card_version?: number | null;
  addable?: boolean;
  selected_by_default?: boolean;
}

export interface RustDetail {
  game: RustGameRow;
  base?: RustPart | null;
  update?: RustPart | null;
  extras?: RustPart[];
  extras_summary?: { have: number; known: number; size_bytes: number; named: number };
  files?: Array<{ path: string; folder: string; file: string; size_bytes: number; kinds: string[]; damaged: boolean; problem?: string | null; compressed?: boolean }>;
}

export interface RustSelection {
  packages: Array<{ path: string; folder: string; application_id: string; title_ids: string[]; storage?: string | null; size_bytes: number; whole_file: boolean }>;
  games: Array<{ application_id: string; label: string; parts: Array<{ title_id: string; kind: string; version: number; size_bytes: number }> }>;
  refused: Array<{ application_id: string; label: string; code: string }>;
  size_bytes: number;
}

const FOLDER_STATES: FolderState[] = ["ready", "not_scanned", "paused", "unreachable", "not_scanned_here"];
const PURPOSES: FolderPurpose[] = ["games", "firmware", "apps", "themes"];
const TAGS: LibraryTag[] = ["damaged", "no_base", "missing_update", "missing_extras", "duplicate", "new_to_card", "update_ready", "extras_ready", "on_card", "not_on_card", "cant_add", "complete"];
const FILTER_IDS: Array<LibraryFilterId | "all"> = ["all", "complete", "missing_update", "missing_extras", "damaged", "duplicate", "no_base", "on_card", "not_on_card", "new_to_card", "update_ready", "extras_ready", "ready", "cant_add"];

/** The engine's part words (`application`, `patch`, `add-on`) as the screens' (`base`, `update`, `extra`). */
export function partKindOf(kind: string): PartKind {
  return kind === "application" ? "base" : kind === "patch" ? "update" : "extra";
}

export function mapFolder(raw: RustFolder): LibraryFolder {
  const counts = raw.counts ?? {};
  return {
    id: raw.label,
    label: raw.label,
    path: raw.path,
    purpose: PURPOSES.find((p) => p === raw.purpose) ?? "games",
    enabled: raw.enabled,
    priority: raw.priority,
    state: FOLDER_STATES.find((s) => s === raw.state) ?? "not_scanned",
    reachable: raw.reachable ?? null,
    lastScan: raw.last_scan ?? null,
    counts: { files: counts.files ?? 0, games: counts.games ?? 0, updates: counts.updates ?? 0, extras: counts.extras ?? 0, damaged: counts.damaged ?? 0 },
    sizeBytes: raw.size_bytes ?? 0,
    freeBytes: raw.free_bytes ?? null,
    totalBytes: raw.total_bytes ?? null,
    changed: raw.changed ?? null,
  };
}

const CONTENT_KINDS: FolderContentKind[] = ["base", "update", "extra", "unrecognised"];
const CONTENT_REASONS: FolderContentReason[] = ["damaged", "needs_keys", "not_a_game"];
export const CONTENT_FILTERS: FolderContentFilter[] = ["all", "games", "updates", "extras", "unrecognised"];

/** What is inside one folder (`library_folder_contents`) as the Contents window uses it. */
export function mapContents(raw: RustContents): FolderContents {
  const counts = raw.counts ?? {};
  return {
    folder: mapFolder(raw.folder),
    counts: { rows: counts.rows ?? 0, files: counts.files ?? 0, games: counts.games ?? 0, updates: counts.updates ?? 0, extras: counts.extras ?? 0, unrecognised: counts.unrecognised ?? 0, damaged: counts.damaged ?? 0 },
    sizeBytes: raw.size_bytes,
    matched: raw.matched,
    matchedBytes: raw.matched_bytes,
    offset: raw.offset,
    limit: raw.limit,
    rows: raw.rows.map((r) => ({
      path: r.path,
      relative: r.relative,
      file: r.file,
      dir: r.dir,
      kind: CONTENT_KINDS.find((k) => k === r.kind) ?? "unrecognised",
      applicationId: r.application_id ?? undefined,
      titleId: r.title_id ?? undefined,
      version: r.version ?? undefined,
      versionLabel: r.version_label ?? undefined,
      name: r.name ?? undefined,
      label: r.label,
      partName: r.part_name ?? undefined,
      sizeBytes: r.size_bytes,
      fileSizeBytes: r.file_size_bytes,
      titlesInFile: r.titles_in_file,
      compressed: r.compressed === true,
      damaged: r.damaged === true,
      reason: CONTENT_REASONS.find((x) => x === r.reason),
      problem: r.problem ?? undefined,
    })),
  };
}

export function mapFolders(raw: { folders: RustFolder[]; packages?: number; last_scan?: number | null }): LibraryFolders {
  return { folders: raw.folders.map(mapFolder), packages: raw.packages ?? 0, lastScan: raw.last_scan ?? null };
}

const version = (raw: RustVersion | null | undefined): LibraryVersion | undefined => (raw ? { version: raw.version, release: raw.release ?? undefined, display: raw.display ?? undefined } : undefined);

function mapCard(raw: RustCardState | null | undefined): LibraryCardState | undefined {
  if (!raw) return undefined;
  return {
    onCard: raw.on_card,
    baseVersion: raw.base_version ?? undefined,
    updateVersion: raw.update_version ?? undefined,
    extras: raw.extras,
    newToCard: raw.new_to_card,
    updateReady: raw.update_ready,
    extrasToAdd: raw.extras_to_add,
    libraryMissingUpdate: raw.library_missing_update,
    extrasOnlyOnCard: raw.extras_only_on_card,
    cantAdd: raw.cant_add === "damaged" || raw.cant_add === "no_game" ? raw.cant_add : undefined,
    addTitleIds: raw.add_title_ids ?? [],
    addBytes: raw.add_bytes ?? 0,
  };
}

export function mapGame(raw: RustGameRow): LibraryGame {
  const source = raw.name_source === "control" || raw.name_source === "online" ? raw.name_source : "title_id";
  return {
    id: raw.id,
    name: raw.name ?? undefined,
    nameSource: source,
    label: raw.name ?? t("library.unnamed", { id: raw.id }),
    publisher: raw.publisher ?? "",
    iconPath: raw.icon ?? undefined,
    base: version(raw.base),
    update: version(raw.update),
    extras: raw.extras ?? { have: 0, known: 0 },
    sizeBytes: raw.size_bytes,
    folders: raw.folders ?? [],
    files: raw.files ?? 0,
    tags: (raw.tags ?? []).filter((tag): tag is LibraryTag => (TAGS as string[]).includes(tag)),
    group: raw.group ?? "",
    card: mapCard(raw.card),
  };
}

export function mapList(raw: RustList): LibraryList {
  const counts = Object.fromEntries(FILTER_IDS.map((id) => [id, raw.counts?.[id] ?? 0])) as LibraryCounts;
  return {
    total: raw.total,
    matched: raw.matched,
    rows: raw.rows.map(mapGame),
    counts,
    groups: raw.groups ?? [],
    folders: raw.folders ?? [],
    packages: raw.packages ?? 0,
    namesPending: raw.names_pending ?? 0,
    card: raw.card ?? undefined,
  };
}

export function mapPart(raw: RustPart): LibraryPart {
  const source = raw.name_source === "card" || raw.name_source === "online" || raw.name_source === "library" ? (raw.name_source as NameSource) : undefined;
  return {
    titleId: raw.title_id,
    kind: partKindOf(raw.kind),
    number: raw.number ?? undefined,
    shortId: raw.short_id,
    version: raw.version,
    release: raw.release ?? undefined,
    sizeBytes: raw.size_bytes,
    name: raw.name ?? undefined,
    nameSource: source,
    label: raw.label,
    inLibrary: raw.in_library,
    folder: raw.folder ?? undefined,
    file: raw.file ?? undefined,
    compressed: raw.compressed === true,
    damaged: raw.damaged === true,
    onCard: raw.on_card ?? undefined,
    cardVersion: raw.card_version ?? undefined,
    addable: raw.addable === true,
    selectedByDefault: raw.selected_by_default === true,
  };
}

export function mapDetail(raw: RustDetail): LibraryGameDetail {
  const files: LibraryFile[] = (raw.files ?? []).map((f) => ({ path: f.path, folder: f.folder, file: f.file, sizeBytes: f.size_bytes, kinds: f.kinds.map(partKindOf), damaged: f.damaged, problem: f.problem ?? undefined, compressed: f.compressed === true }));
  const summary = raw.extras_summary ?? { have: 0, known: 0, size_bytes: 0, named: 0 };
  return {
    game: mapGame(raw.game),
    base: raw.base ? mapPart(raw.base) : undefined,
    update: raw.update ? mapPart(raw.update) : undefined,
    extras: (raw.extras ?? []).map(mapPart),
    extrasSummary: { have: summary.have, known: summary.known, sizeBytes: summary.size_bytes, named: summary.named },
    files,
  };
}

export function mapSelection(raw: RustSelection): LibrarySelection {
  return {
    games: raw.games.map((g) => ({ applicationId: g.application_id, label: g.label, parts: g.parts.map((p) => ({ titleId: p.title_id, kind: partKindOf(p.kind), version: p.version, sizeBytes: p.size_bytes })) })),
    refused: raw.refused.map((r) => ({ applicationId: r.application_id, label: r.label, code: (["unknown_game", "damaged", "no_game", "nothing_to_add"] as const).find((c) => c === r.code) ?? "nothing_to_add" })),
    sizeBytes: raw.size_bytes,
    packageCount: raw.packages.length,
  };
}

/** The engine's scan report (`ScanReport`) as the summary the screen needs. */
export function mapScanSummary(raw: { packages?: number; inspected?: number; reused?: number; failed?: number; cancelled?: boolean; elapsed_ms?: number }): LibraryScanSummary {
  return { packages: raw.packages ?? 0, inspected: raw.inspected ?? 0, reused: raw.reused ?? 0, failed: raw.failed ?? 0, cancelled: raw.cancelled === true, elapsedMs: raw.elapsed_ms ?? 0 };
}

export interface RustProgress {
  stage: string;
  message: string;
  done?: number | null;
  total?: number | null;
  found?: Record<string, number> | null;
  discovered?: Array<{ id: string; label: string; kind?: string | null; result?: string | null }> | null;
}

/**
 * A library scan's event (stage `library:walking`, `library:inspecting` or `library:done`) as a job progress with a plain sentence. The
 * engine's message is a short friendly name (never a path); the sentence is built here from `t()`. Other events give null.
 */
export function mapScanEvent(p: RustProgress): JobProgress | null {
  if (!p.stage.startsWith("library:")) return null;
  const phase = p.stage.slice("library:".length);
  const name = p.message.trim();
  const message = phase === "walking" ? (name ? t("library.scan.walking", { folder: name }) : t("library.scan.starting")) : phase === "done" ? t("library.scan.finished") : name ? t("library.scan.looking", { name }) : t("library.scan.looking.plain");
  const discovered: Discovery[] = (p.discovered ?? []).map((d) => ({ id: d.id, label: d.label, kind: d.kind ?? undefined }));
  return {
    stage: p.stage,
    message,
    // While walking, `done` counts files seen and there is no total yet: the loader shows "N so far".
    done: p.done ?? undefined,
    total: p.total ?? undefined,
    found: p.found ?? undefined,
    discovered: discovered.length > 0 ? discovered : undefined,
  };
}
