// ./src/api/storageMap.ts
/** The engine's snake_case storage JSON as the screens use it. Nothing is worked out here: the numbers, paths and reasons are the engine's. */
import type { FreeableId, StorageEntry, StorageItem, StorageItemId, StorageOutcome, StoragePlan, StorageSettings, StorageStatus } from "./storageTypes";

interface RustEntry {
  id: string;
  card?: string | null;
  bytes?: number;
  created?: number | null;
  keep?: boolean;
  why_kept?: string | null;
}

interface RustItem {
  id: string;
  folder?: string;
  bytes?: number;
  files?: number;
  newest?: number | null;
  freeable?: boolean;
  would_free?: number;
  partial?: boolean;
  entries?: RustEntry[];
  biggest?: Array<{ name: string; bytes: number }>;
}

export interface RustStorageSettings {
  auto_free?: boolean;
  downloads_days?: number;
  keep_per_card?: number;
  last_auto_run?: number | null;
}

export interface RustStorageStatus {
  items?: RustItem[];
  total_bytes?: number;
  settings?: RustStorageSettings;
}

export interface RustStoragePlan {
  item: string;
  plan_hash?: string;
  remove?: Array<{ path: string; bytes: number; why: string }>;
  kept?: Array<{ path: string; why: string }>;
  bytes?: number;
  files?: number;
  nothing_to_do?: boolean;
}

export interface RustStorageOutcome {
  item: string;
  removed?: number;
  freed_bytes?: number;
  failed?: Array<{ path: string; why: string }>;
}

const mapEntry = (e: RustEntry): StorageEntry => ({ id: e.id, card: e.card ?? null, bytes: e.bytes ?? 0, created: e.created ?? null, keep: e.keep ?? false, whyKept: e.why_kept ?? null });

const mapItem = (i: RustItem): StorageItem => ({
  id: i.id as StorageItemId,
  folder: i.folder ?? "",
  bytes: i.bytes ?? 0,
  files: i.files ?? 0,
  newest: i.newest ?? null,
  freeable: i.freeable ?? false,
  wouldFree: i.would_free ?? 0,
  partial: i.partial ?? false,
  entries: (i.entries ?? []).map(mapEntry),
  biggest: i.biggest ?? [],
});

export const mapStorageSettings = (s: RustStorageSettings | undefined | null): StorageSettings => ({ autoFree: s?.auto_free ?? true, downloadsDays: s?.downloads_days ?? 30, keepPerCard: s?.keep_per_card ?? 5, lastAutoRun: s?.last_auto_run ?? null });

export const mapStorageStatus = (s: RustStorageStatus): StorageStatus => ({ items: (s.items ?? []).map(mapItem), totalBytes: s.total_bytes ?? 0, settings: mapStorageSettings(s.settings) });

export const mapStoragePlan = (p: RustStoragePlan): StoragePlan => ({ item: p.item as FreeableId, planHash: p.plan_hash ?? "", remove: p.remove ?? [], kept: p.kept ?? [], bytes: p.bytes ?? 0, files: p.files ?? 0, nothingToDo: p.nothing_to_do ?? false });

export const mapStorageOutcome = (o: RustStorageOutcome): StorageOutcome => ({ item: o.item as FreeableId, removed: o.removed ?? 0, freedBytes: o.freed_bytes ?? 0, failed: o.failed ?? [] });
