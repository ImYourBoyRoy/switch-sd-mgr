// ./src/api/restoreTypes.ts
/**
 * The JSON of "Put my emuMMC back from a backup" (`cmd_emummc_backups`, `cmd_emummc_restore`; docs/API_SURFACE.md), as the engine sends it. The
 * screen never asks for a path: the engine lists the backup images and the person picks one. Read-only until the plan's `plan_hash` is confirmed.
 */

/** One backup image the engine found (a raw copy of the card's emuMMC partition). */
export interface EmummcBackupImage {
  /** What `cmd_emummc_restore` takes as `image` (never typed by a person). */
  path: string;
  file_name: string;
  bytes: number;
  /** RFC 3339, or null when the system does not say. */
  modified: string | null;
  /** `file`: a `.sha256` file sits next to it and the restore checks the image against it; `absent`: nothing proves the copy is intact. */
  checksum: "file" | "absent";
  /** Exactly the size of this card's emuMMC partition; null when that size is not known (an emuMMC kept as files). */
  fits: boolean | null;
}

export interface EmummcBackups {
  folder: string;
  images: EmummcBackupImage[];
  card_partition_bytes: number | null;
  summary: string;
}

/** What the `.sha256` file next to the image said (a mismatch or an unreadable file refuses the restore before anything is written). */
export interface EmummcChecksum {
  status: "match" | "mismatch" | "unreadable" | "absent";
  file: string | null;
  recorded: string | null;
  /** What the image hashes to (SHA-256, hex). */
  actual: string;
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
  undo_file: string | null;
  undo_confirm: string | null;
  undo_command: string | null;
  verified: { ranges_checked: number; bytes_checked: number; ok: boolean; first_difference: number | null } | null;
  summary: string;
  next: string;
}
