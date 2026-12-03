// ./src/api/storageTypes.ts
/** What the app keeps on this computer and the safe way to free it (the engine's `storage_status`, `storage_plan`, `storage_free`, `storage_settings`). */

export type StorageItemId = "downloads" | "stage" | "app_caches" | "names_db" | "undo_files" | "saved_runs" | "backups";

/** The things a person can free (the backups are shown and never freed). */
export type FreeableId = Exclude<StorageItemId, "backups">;

/** One saved copy (an undo file or the saved old files of a change) and whether freeing keeps it. */
export interface StorageEntry {
  id: string;
  card: string | null;
  bytes: number;
  /** Seconds since 1970. */
  created: number | null;
  keep: boolean;
  whyKept: string | null;
}

export interface StorageItem {
  id: StorageItemId;
  folder: string;
  bytes: number;
  files: number;
  /** Seconds since 1970 of the newest thing in it. */
  newest: number | null;
  freeable: boolean;
  /** What freeing it with the usual rules gives back. */
  wouldFree: number;
  /** The count stopped at a limit. */
  partial: boolean;
  entries: StorageEntry[];
  biggest: Array<{ name: string; bytes: number }>;
}

export interface StorageSettings {
  /** Once a day at start, free the downloads cache and the prepared files nothing needs. */
  autoFree: boolean;
  downloadsDays: number;
  keepPerCard: number;
  lastAutoRun: number | null;
}

export interface StorageStatus {
  items: StorageItem[];
  totalBytes: number;
  settings: StorageSettings;
}

export interface StorageRequest {
  item: FreeableId;
  /** Downloads only: keep what is newer than this many days. */
  olderThanDays?: number;
  /** Saved copies only: keep the newest this many of every card. */
  keep?: number;
}

export interface StoragePlan {
  item: FreeableId;
  planHash: string;
  remove: Array<{ path: string; bytes: number; why: string }>;
  kept: Array<{ path: string; why: string }>;
  bytes: number;
  files: number;
  nothingToDo: boolean;
}

export interface StorageOutcome {
  item: FreeableId;
  removed: number;
  freedBytes: number;
  failed: Array<{ path: string; why: string }>;
}

export interface StorageSettingsChange {
  autoFree?: boolean;
  downloadsDays?: number;
  keepPerCard?: number;
}
