// ./src/api/cloneMap.ts
/**
 * Pure translators for "Clone to a new SD card": the engine's `clone-plan` JSON (docs/API_SURFACE.md) to the UI model in types.ts,
 * and the UI's request to the engine's `ClonePlanRequest`. No invoke, no state; the real adapter and the mock engine both go through
 * `mapClonePlan`, so the screen sees one shape. The engine's own plain sentences (category labels and explanations, layout summaries,
 * what each layout carries, the reasons and refusals) pass through as written; everything else on the screen comes from en.json.
 */
import type {
  CloneCategory,
  CloneDeselect,
  CloneFit,
  CloneItem,
  CloneLayout,
  CloneLayoutId,
  ClonePlan,
  CloneRequest,
} from "./types";

export interface RustCloneItem {
  id: string;
  kind: string;
  label: string;
  path?: string | null;
  application_id?: string;
  bytes?: number;
  count?: number | null;
  selectable?: boolean;
  skipped?: boolean;
  children?: Array<{ path: string; bytes?: number; count?: number; skipped?: boolean }>;
  details?: { has_update?: boolean; dlc_count?: number };
}

export interface RustCloneCategory {
  id: string;
  label: string;
  explanation: string;
  bytes: number;
  count?: number | null;
  files?: number;
  size_known?: boolean;
  present?: boolean;
  selectable?: boolean;
  selected_by_default?: boolean;
  selected?: boolean;
  selected_bytes?: number;
  skipped_bytes?: number;
  requires?: string[];
  carried_by?: string[];
  unavailable_reason?: string | null;
  items?: RustCloneItem[];
  more?: { count?: number; bytes?: number };
  details?: Record<string, unknown>;
}

export interface RustCloneDeselect {
  kind: string;
  id: string;
  label: string;
  category?: string;
  frees_bytes?: number;
}

export interface RustCloneLayout {
  id: string;
  name: string;
  label: string;
  plain_summary: string;
  available?: boolean;
  unavailable_reason?: string | null;
  recommended?: boolean;
  carries?: string[];
  does_not_carry?: string[];
  fit: {
    needed_bytes: number;
    free_bytes?: number | null;
    over_by_bytes?: number | null;
    fits?: boolean | null;
    reason?: string | null;
    minimum_needed_bytes?: number;
  };
  warnings?: string[];
  deselect_to_fit?: RustCloneDeselect[];
}

export interface RustClonePlan {
  version?: number;
  source: {
    kind: string;
    label?: string | null;
    size_bytes?: number | null;
    is_main_card?: boolean;
    has_emummc?: boolean;
    emummc?: { kind?: string; raw_partition_bytes?: number | null; system_software?: string | null } | null;
    used_bytes?: number;
    files?: number;
  };
  destination: { kind: string; label?: string | null; size_bytes?: number | null; note?: string | null };
  layouts: RustCloneLayout[];
  categories: RustCloneCategory[];
  selection: { layout?: string | null; viewed_layout: string; keep?: string[]; skip_games?: string[]; skip_folders?: string[] };
  deselect_to_fit?: RustCloneDeselect[];
  executable: boolean;
  refusals?: Array<{ code: string; message: string }>;
  warnings?: string[];
  notes?: string[];
  plan_hash: string;
}

/** What the engine takes (`ClonePlanRequest`): the field names are the command line flags with underscores. */
export interface RustCloneRequest {
  source: string;
  keep?: string[];
  skip_game?: string[];
  skip_folder?: string[];
  layout?: string;
  to?: string;
  to_size?: number;
  margin_percent?: number;
  cluster_kib?: number;
}

const LAYOUTS: CloneLayoutId[] = ["A", "B", "C"];
const layoutId = (raw: string | null | undefined): CloneLayoutId => (LAYOUTS.find((l) => l === raw) ?? "A");

/** The engine's request for a UI request. Empty lists are left out so "nothing chosen" stays "the defaults". */
export function toRustCloneRequest(request: CloneRequest): RustCloneRequest {
  const out: RustCloneRequest = { source: request.source };
  if (request.keep !== undefined) out.keep = request.keep;
  if (request.skipGames.length > 0) out.skip_game = request.skipGames;
  if (request.skipFolders.length > 0) out.skip_folder = request.skipFolders;
  if (request.layout) out.layout = request.layout;
  if (request.destination.kind === "card") out.to = request.destination.cardId;
  if (request.destination.kind === "size") out.to_size = Math.round(request.destination.bytes);
  if (request.marginPercent !== undefined) out.margin_percent = request.marginPercent;
  if (request.clusterKib !== undefined) out.cluster_kib = request.clusterKib;
  return out;
}

function mapItem(item: RustCloneItem): CloneItem {
  const kind = (["folder", "game", "emummc_game", "files"] as const).find((k) => k === item.kind) ?? "files";
  return {
    id: item.id,
    kind,
    label: item.label,
    path: item.path ?? null,
    applicationId: item.application_id,
    bytes: item.bytes ?? 0,
    count: item.count ?? null,
    // A game on console storage inside the emuMMC is never selectable on its own, whatever the engine says.
    selectable: kind === "emummc_game" || kind === "files" ? false : item.selectable === true,
    skipped: item.skipped === true,
    children: (item.children ?? []).map((c) => ({ path: c.path, bytes: c.bytes ?? 0, count: c.count ?? 0, skipped: c.skipped === true })),
    hasUpdate: item.details?.has_update,
    dlcCount: item.details?.dlc_count,
  };
}

function mapCategory(c: RustCloneCategory): CloneCategory {
  return {
    id: c.id,
    label: c.label,
    explanation: c.explanation,
    bytes: c.bytes,
    count: c.count ?? null,
    files: c.files ?? 0,
    sizeKnown: c.size_known !== false,
    present: c.present !== false,
    selectable: c.selectable !== false,
    selectedByDefault: c.selected_by_default !== false,
    selected: c.selected === true,
    selectedBytes: c.selected_bytes ?? 0,
    skippedBytes: c.skipped_bytes ?? 0,
    requires: c.requires ?? [],
    carriedBy: (c.carried_by ?? []).map(layoutId),
    unavailableReason: c.unavailable_reason ?? null,
    items: (c.items ?? []).map(mapItem),
    moreCount: c.more?.count ?? 0,
    moreBytes: c.more?.bytes ?? 0,
    details: c.details ?? {},
  };
}

function mapDeselect(d: RustCloneDeselect): CloneDeselect {
  const kind = d.kind === "game" || d.kind === "folder" ? d.kind : "category";
  return { kind, id: d.id, label: d.label, category: d.category ?? "", freesBytes: d.frees_bytes ?? 0 };
}

function mapFit(f: RustCloneLayout["fit"]): CloneFit {
  return {
    neededBytes: f.needed_bytes,
    freeBytes: f.free_bytes ?? null,
    overByBytes: f.over_by_bytes ?? null,
    fits: f.fits ?? null,
    reason: f.reason ?? null,
    minimumNeededBytes: f.minimum_needed_bytes ?? f.needed_bytes,
  };
}

function mapLayout(l: RustCloneLayout): CloneLayout {
  return {
    id: layoutId(l.id),
    name: l.name,
    label: l.label,
    plainSummary: l.plain_summary,
    available: l.available !== false,
    unavailableReason: l.unavailable_reason ?? null,
    recommended: l.recommended === true,
    carries: l.carries ?? [],
    doesNotCarry: l.does_not_carry ?? [],
    fit: mapFit(l.fit),
    warnings: l.warnings ?? [],
    deselectToFit: (l.deselect_to_fit ?? []).map(mapDeselect),
  };
}

export function mapClonePlan(raw: RustClonePlan): ClonePlan {
  const s = raw.source;
  const emummcKind = s.emummc?.kind === "partition" || s.emummc?.kind === "file" || s.emummc?.kind === "unknown" ? s.emummc.kind : null;
  const kind = s.kind === "folder" || s.kind === "image" ? s.kind : "card";
  const dkind = raw.destination.kind === "card" || raw.destination.kind === "size" || raw.destination.kind === "image" ? raw.destination.kind : "none";
  return {
    source: {
      kind,
      label: s.label ?? null,
      sizeBytes: s.size_bytes ?? null,
      isMainCard: s.is_main_card === true,
      hasEmummc: s.has_emummc === true,
      emummcKind,
      emummcBytes: s.emummc?.raw_partition_bytes ?? null,
      systemSoftware: s.emummc?.system_software ?? null,
      usedBytes: s.used_bytes ?? 0,
      files: s.files ?? 0,
    },
    destination: { kind: dkind, label: raw.destination.label ?? null, sizeBytes: raw.destination.size_bytes ?? null, note: raw.destination.note ?? null },
    layouts: raw.layouts.map(mapLayout),
    categories: raw.categories.map(mapCategory),
    selection: {
      layout: raw.selection.layout ? layoutId(raw.selection.layout) : null,
      viewedLayout: layoutId(raw.selection.viewed_layout),
      keep: raw.selection.keep ?? [],
      skipGames: raw.selection.skip_games ?? [],
      skipFolders: raw.selection.skip_folders ?? [],
    },
    deselectToFit: (raw.deselect_to_fit ?? []).map(mapDeselect),
    executable: raw.executable === true,
    refusals: (raw.refusals ?? []).map((r) => ({ code: r.code, message: r.message })),
    warnings: raw.warnings ?? [],
    notes: raw.notes ?? [],
    planHash: raw.plan_hash,
  };
}
