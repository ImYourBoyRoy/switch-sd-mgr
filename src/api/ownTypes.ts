// ./src/api/ownTypes.ts
/** The TypeScript shapes of the "Your own files" JSON (`own_files_status`, `own_files_plan`, `own_files_apply`, `own_files_save_plan`, `own_files_save`): the engine's own words, never re-derived here. */

/** What a file is, from its content. */
export type OwnKind = "theme" | "script" | "boot_picture" | "payload" | "app" | "other";

/** How a file of the folder compares with the card. */
export type OwnState = "same" | "missing" | "different";

export interface OwnFileRow {
  /** Where it is (or goes) on the card. */
  path: string;
  /** Its path in the folder. */
  rel: string;
  kind: OwnKind;
  size: number;
  state: OwnState;
  /** This plan puts it on the card. */
  will_put: boolean;
}

export interface OwnGroup {
  kind: OwnKind;
  total: number;
  same: number;
  missing: number;
  different: number;
}

/** A file that is not placed, and why, in the three plain parts. */
export interface OwnLeftOut {
  path: string;
  code: string;
  what_happened: string;
  still_safe: string;
  what_to_do: string;
}

export interface OwnCounts {
  total: number;
  same: number;
  missing: number;
  different: number;
  left_out: number;
  will_put: number;
  replaces: number;
  kept: number;
}

/** `own_files_status` and `own_files_plan`. */
export interface OwnFilesView {
  card: string;
  is_main: boolean;
  writable: boolean;
  writable_reason: string | null;
  folder: string;
  folder_exists: boolean;
  /** What apply needs as confirm (empty for a status, and when there is nothing to put). */
  plan_hash: string;
  executable: boolean;
  replace_different: boolean;
  sentence: string;
  undo: string;
  counts: OwnCounts;
  groups: OwnGroup[];
  files: OwnFileRow[];
  left_out: OwnLeftOut[];
  bytes_new: number;
}

export interface OwnVerified {
  ok: boolean;
  checked: number;
  files: Array<{ path: string; expected_sha256: string; found_sha256: string | null; same: boolean }>;
}

/** `own_files_apply`. */
export interface OwnApplyView {
  plan_hash: string;
  card: string;
  undo_id: string;
  run: string;
  resumed: boolean;
  files_written: number;
  bytes_written: number;
  verified: OwnVerified;
  summary: string;
}

export interface OwnSaveRow {
  /** Path on the card. */
  path: string;
  /** Where it goes in the folder. */
  rel: string;
  kind: OwnKind;
  size: number;
  state: OwnState;
}

/** `own_files_save_plan` and `own_files_save`. */
export interface OwnSaveView {
  card: string;
  folder: string;
  plan_hash: string;
  executable: boolean;
  sentence: string;
  new: number;
  same: number;
  different: number;
  files: OwnSaveRow[];
  added: string[];
}
