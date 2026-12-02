// ./src/api/backupTypes.ts
/**
 * The JSON of the Backups screen (`cmd_emummc_backups`, `cmd_emummc_backup_plan`, `cmd_emummc_backup`, `cmd_emummc_backup_verify`,
 * `cmd_emummc_backup_record`, `cmd_emummc_restore`; docs/API_SURFACE.md), as the engine sends it. The screen never asks for a path: the engine lists the
 * backups and the person picks one. A backup is read-only on the card and written only on this computer; a restore is read-only until its `plan_hash`
 * is confirmed, and a backup that is not known to come from this card and console needs the stronger confirmation (`guard`).
 */

/** Which card a backup came from, as far as it could be read (null: not read, never guessed). */
export interface BackupCardIdentity {
  label: string | null;
  /** The disk signature in the card's partition table. */
  mbr_signature: string | null;
  /** The volume serial of the card's data partition, `8A7B-667C`. */
  fat_serial: string | null;
  size_bytes: number | null;
  partition_start: number | null;
  partition_bytes: number | null;
}

/** Which console the keys belong to: a short code, never a key; null when there is none (or only zeros). */
export interface BackupConsole {
  fingerprint: string | null;
  keys_source: string | null;
}

export type BackupReason = "manual" | "before firmware update" | "before restore";

/** The record of one backup (`<image>.manifest.json`). */
export interface BackupManifest {
  format: number;
  id: string;
  /** RFC 3339, UTC. */
  created: string;
  app_version: string;
  reason: BackupReason;
  source: BackupCardIdentity;
  console: BackupConsole;
  emummc: { kind: "partition" | "files" | null; bytes: number | null };
  firmware_version: string | null;
  image: { file: string; bytes: number; sha256: string };
  verified_at: string | null;
  check_failed_at?: string | null;
}

/** Whether a backup came from this card and this console. */
export type BackupGuardClass = "match" | "different_card" | "different_console" | "unknown";

/** One backup the engine found, with its record. */
export interface EmummcBackupImage {
  /** What `cmd_emummc_restore` takes as `image` (never typed by a person). */
  path: string;
  file_name: string;
  bytes: number;
  /** RFC 3339, or null when the system does not say. */
  modified: string | null;
  /** `file`: a `.sha256` file sits next to it; `absent`: there is none. */
  checksum: "file" | "absent";
  /** Exactly the size this card's emuMMC needs; null when no card was named or it has no emuMMC. */
  fits: boolean | null;
  record: "present" | "absent" | "damaged";
  record_note: string | null;
  manifest: BackupManifest | null;
  /** `verified`: read back and matched; `not_checked`; `damaged`: a check found it is not what was recorded; `changed`: its size is not the recorded one. */
  verified: "verified" | "not_checked" | "damaged" | "changed";
  /** For the named card (null when none was named). */
  guard: BackupGuardClass | null;
  layout: "ok" | "missing" | "size_differs" | "type_differs" | null;
}

/** Whether the repository holds a backup of the named card's emuMMC: the same card and console, kind and size. */
export interface BackupsForCard {
  state: "none" | "unchecked" | "verified";
  newest_id: string | null;
  newest_created: string | null;
  newest_verified_at: string | null;
}

export interface EmummcBackups {
  folder: string;
  images: EmummcBackupImage[];
  card_partition_bytes: number | null;
  card: { label: string | null; kind: "partition" | "files" | null; emummc_bytes: number | null; console: string | null; keys_source: string | null } | null;
  for_card: BackupsForCard | null;
  summary: string;
}

/** What a backup of the card's emuMMC would be (read-only). */
export interface EmummcBackupPlan {
  card: string;
  kind: "partition" | "files";
  emummc_bytes: number;
  image_bytes: number;
  folder: string;
  free_bytes: number | null;
  reserve_bytes: number;
  enough_space: boolean;
  short_by_bytes: number | null;
  minutes_low: number;
  minutes_high: number;
  card_identity: BackupCardIdentity;
  console: BackupConsole;
  firmware_version: string | null;
  reason: BackupReason;
  existing: BackupsForCard;
  plan_hash: string;
  plan_line: string;
  summary: string;
  next: string;
}

/** The backup that was made and read back. */
export interface EmummcBackup {
  card: string;
  outcome: "backed_up";
  image: string;
  checksum_file: string;
  manifest_file: string;
  manifest: BackupManifest;
  verified: boolean;
  copy_seconds: number;
  verify_seconds: number;
  summary: string;
  next: string;
}

export interface EmummcBackupVerify {
  image: string;
  /** `match`: intact; `mismatch`: damaged, do not restore from it; `unrecorded`: nothing to compare it with. */
  outcome: "match" | "mismatch" | "unrecorded";
  bytes: number;
  sha256: string;
  recorded_sha256: string | null;
  verified_at: string | null;
  manifest: BackupManifest | null;
  seconds: number;
  summary: string;
  next: string;
}

export interface EmummcBackupRecord {
  image: string;
  outcome: "recorded";
  manifest: BackupManifest;
  matched_checksum_file: boolean;
  seconds: number;
  summary: string;
  next: string;
}

/** What the `.sha256` file next to the image said (a mismatch or an unreadable file refuses the restore before anything is written). */
export interface EmummcChecksum {
  status: "match" | "mismatch" | "unreadable" | "absent";
  file: string | null;
  recorded: string | null;
  /** What the image hashes to (SHA-256, hex). */
  actual: string;
}

/** Who a restore's backup came from and what a write needs because of it. */
export interface RestoreGuard {
  identity: BackupGuardClass;
  layout: "ok";
  /** True for everything but `match`: the card's name typed, and the tick "I know this replaces the emuMMC on this card". */
  strong_confirmation: boolean;
  /** What must be typed. */
  confirm_name: string;
  /** One plain sentence that names both consoles and both cards. */
  sentence: string;
  reason: string;
  record: "present" | "absent" | "damaged";
  backup: { id: string; created: string; reason: string; card_label: string | null; console: string | null; firmware_version: string | null; verified_at: string | null } | null;
  target: { label: string | null; console: string | null; keys_source: string | null };
}

/** The typed name and the tick a stronger confirmation needs. */
export interface RestoreConfirmation {
  name: string;
  acknowledge: boolean;
}

/** The plan (a dry run) and the result (a confirmed run) are the same shape; `outcome` says which. */
export interface EmummcRestore {
  card: string;
  image: string;
  /** `planned` (nothing written), `applied` (written and read back) or `nothing_to_do` (the card already holds the image). */
  outcome: "planned" | "applied" | "nothing_to_do";
  dry_run: boolean;
  image_bytes: number;
  checksum: EmummcChecksum;
  bytes_compared: number;
  compared_seconds: number;
  /** How many areas differ and how many bytes would be (were) written. */
  ranges_to_write: number;
  bytes_to_write: number;
  card_version: string | null;
  image_version: string | null;
  versions_note: string;
  plan_hash: string;
  plan_line: string;
  /** Said before anything is written: everything done in the emuMMC since the backup is replaced. */
  warning: string;
  guard: RestoreGuard;
  /** What the app does first to be able to put the card back: it saves the old bytes of every changed place. */
  safety_copy: string;
  undo_file: string | null;
  undo_confirm: string | null;
  undo_command: string | null;
  verified: { ranges_checked: number; bytes_checked: number; ok: boolean; first_difference: number | null } | null;
  summary: string;
  next: string;
}
