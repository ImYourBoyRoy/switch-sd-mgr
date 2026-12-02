// ./src/api/mockBackups.ts
/**
 * Made-up answers for the Backups screen on the mock engine (`?mock=1`, tests): a repository of backups that behaves like the real one (a backup of
 * this card's emuMMC that was read back, one that was never checked, one from another console, one with no record, one of the wrong size), the plan
 * and the work of a new backup, the verify and the "add a record" steps, and the restore's comparison with its guard and its confirmed run. Names, sizes
 * and console codes are invented in the shape of the real ones; the guard classes are decided here the way the engine decides them (the console code
 * first, then the card's disk signature).
 */
import type { BackupGuardClass, BackupManifest, BackupReason, EmummcBackup, EmummcBackupImage, EmummcBackupPlan, EmummcBackupRecord, EmummcBackupVerify, EmummcBackups, EmummcRestore } from "./backupTypes";
import type { JobProgress } from "./types";

export const MOCK_FOLDER = "/home/me/switch-sd-backups";
/** The size of the made-up card's emuMMC partition (the real one is 31305236480 bytes). */
export const MOCK_PARTITION_BYTES = 31_305_236_480;
/** The console code of the made-up SWITCHTEST card (the same one its care facts carry). */
export const CODE_TEST = "7F3A-9C21-04D8-B3E6";
/** Another console (the owner's second one). */
export const CODE_OTHER = "4D2B-A07E-91C3-5BF2";

/** What the made-up cards are, as far as a backup's record can tell them apart. */
const IDENTITIES: Record<string, { mbr: string; serial: string; size: number; console: string }> = {
  SWITCHTEST: { mbr: "85f737ee", serial: "8A7B-667C", size: 62_534_975_488, console: CODE_TEST },
  "SWITCH SD": { mbr: "3bdfa55d", serial: "18EF-3940", size: 253_480_000_000, console: CODE_TEST },
  SWITCH2: { mbr: "3bdfa55e", serial: "18EF-3941", size: 253_480_000_000, console: CODE_OTHER },
};
const identityOf = (label: string) => IDENTITIES[label] ?? { mbr: "00000000", serial: "0000-0000", size: 0, console: CODE_TEST };

export type MockBackupsKind = "several" | "none" | "nofit" | "verified" | "unchecked";

function manifest(id: string, over: Omit<Partial<BackupManifest>, "console"> & { label: string; console: string | null; bytes?: number; kind?: "partition" | "files" }): BackupManifest {
  const who = identityOf(over.label);
  const bytes = over.bytes ?? MOCK_PARTITION_BYTES;
  return {
    format: 1,
    id,
    created: over.created ?? "2026-12-01T10:15:00Z",
    app_version: "0.9.0",
    reason: over.reason ?? "manual",
    source: { label: over.label, mbr_signature: who.mbr, fat_serial: who.serial, size_bytes: who.size, partition_start: 31_259_131_904, partition_bytes: bytes },
    console: { fingerprint: over.console, keys_source: over.console ? "card_file" : null },
    emummc: { kind: over.kind ?? "partition", bytes },
    firmware_version: over.firmware_version ?? "23.5.0",
    image: { file: `${id}.img`, bytes, sha256: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" },
    verified_at: over.verified_at ?? null,
    check_failed_at: over.check_failed_at ?? null,
  };
}

function image(id: string, m: BackupManifest | null, over: Partial<EmummcBackupImage> = {}): EmummcBackupImage {
  return {
    path: `${MOCK_FOLDER}/${id}.img`,
    file_name: `${id}.img`,
    bytes: m?.image.bytes ?? MOCK_PARTITION_BYTES,
    modified: m?.created ?? "2026-11-25T14:46:57Z",
    checksum: "file",
    fits: null,
    record: m ? "present" : "absent",
    record_note: null,
    manifest: m,
    verified: m ? (m.verified_at ? "verified" : "not_checked") : "not_checked",
    guard: null,
    layout: null,
    ...over,
  };
}

/** The repository the mock starts with. */
function seed(kind: MockBackupsKind): EmummcBackupImage[] {
  const own = image("emummc-SWITCHTEST-20261201-101500", manifest("emummc-SWITCHTEST-20261201-101500", { label: "SWITCHTEST", console: CODE_TEST, created: "2026-12-01T10:15:00Z", verified_at: "2026-12-01T10:48:00Z" }));
  const unchecked = image("emummc-SWITCHTEST-20261120-091200", manifest("emummc-SWITCHTEST-20261120-091200", { label: "SWITCHTEST", console: CODE_TEST, created: "2026-11-20T09:12:00Z", firmware_version: "21.2.0", reason: "before firmware update" }));
  const other = image("emummc-SWITCH2-20261128-200000", manifest("emummc-SWITCH2-20261128-200000", { label: "SWITCH2", console: CODE_OTHER, created: "2026-11-28T20:00:00Z", firmware_version: "22.1.0", verified_at: "2026-11-28T20:40:00Z" }));
  const unrecorded = image("emummc-sdc2-20261125-144657-BEFORE-firmware", null, { modified: "2026-11-25T14:46:57Z" });
  const small = image("emummc-SMALLCARD-20261002-183000", manifest("emummc-SMALLCARD-20261002-183000", { label: "SMALLCARD", console: CODE_TEST, created: "2026-10-02T18:30:00Z", bytes: 15_032_385_536, verified_at: "2026-10-02T19:00:00Z" }));
  switch (kind) {
    case "none":
      return [];
    case "nofit":
      return [small];
    case "verified":
      return [own];
    case "unchecked":
      return [unchecked];
    default:
      return [own, other, unrecorded, unchecked];
  }
}

export interface MockRepositoryOptions {
  kind: MockBackupsKind;
  /** The card has no emuMMC partition (the backups cannot go onto it, and it cannot be backed up). */
  noEmummc?: boolean;
  /** Free bytes where backups go. */
  freeBytes?: number;
}

/** The identity words the engine would give for a backup and the card (`label`). */
export function guardOf(m: BackupManifest | null, label: string): BackupGuardClass {
  const target = identityOf(label);
  if (!m || !m.console.fingerprint) return "unknown";
  if (m.console.fingerprint !== target.console) return "different_console";
  return m.source.mbr_signature === target.mbr && m.source.fat_serial === target.serial ? "match" : "different_card";
}

export function layoutOf(m: BackupManifest | null, noEmummc: boolean): "ok" | "missing" | "size_differs" | "type_differs" {
  if (noEmummc) return "missing";
  if (m?.emummc.kind && m.emummc.kind !== "partition") return "type_differs";
  if (m?.emummc.bytes && m.emummc.bytes !== MOCK_PARTITION_BYTES) return "size_differs";
  return "ok";
}

/** A made-up repository: a list that changes when a backup is made, checked or given a record. */
export function createMockRepository(options: MockRepositoryOptions) {
  let items = seed(options.kind);
  const noEmummc = options.noEmummc === true;
  const free = options.freeBytes ?? 120_000_000_000;
  let counter = 0;

  const forCard = (label: string, listed: EmummcBackupImage[]) => {
    const mine = listed.filter((i) => i.guard === "match" && i.layout === "ok" && i.manifest && i.verified !== "damaged" && i.verified !== "changed");
    const best = mine.find((i) => i.verified === "verified") ?? mine[0];
    void label;
    return best?.manifest ? { state: best.verified === "verified" ? ("verified" as const) : ("unchecked" as const), newest_id: best.manifest.id, newest_created: best.manifest.created, newest_verified_at: best.manifest.verified_at } : { state: "none" as const, newest_id: null, newest_created: null, newest_verified_at: null };
  };

  const list = (label: string): EmummcBackups => {
    const who = identityOf(label);
    const listed = items
      .map((i) => ({ ...i, guard: guardOf(i.manifest, label), layout: layoutOf(i.manifest, noEmummc), fits: noEmummc ? null : i.bytes === MOCK_PARTITION_BYTES }))
      .sort((a, b) => (b.manifest?.created ?? b.modified ?? "").localeCompare(a.manifest?.created ?? a.modified ?? ""));
    return {
      folder: MOCK_FOLDER,
      images: listed,
      card_partition_bytes: noEmummc ? null : MOCK_PARTITION_BYTES,
      card: { label, kind: noEmummc ? null : "partition", emummc_bytes: noEmummc ? null : MOCK_PARTITION_BYTES, console: who.console, keys_source: "card_file" },
      for_card: forCard(label, listed),
      summary: listed.length === 0 ? `No backup images (.img) were found in ${MOCK_FOLDER}.` : `${listed.length} backup images were found in ${MOCK_FOLDER}.`,
    };
  };

  const plan = (label: string, reason: BackupReason): EmummcBackupPlan => {
    const who = identityOf(label);
    const enough = free >= MOCK_PARTITION_BYTES + 16_106_127_360;
    return {
      card: `card:${label}`,
      kind: "partition",
      emummc_bytes: MOCK_PARTITION_BYTES,
      image_bytes: MOCK_PARTITION_BYTES,
      folder: MOCK_FOLDER,
      free_bytes: free,
      reserve_bytes: 16_106_127_360,
      enough_space: enough,
      short_by_bytes: enough ? null : MOCK_PARTITION_BYTES + 16_106_127_360 - free,
      minutes_low: 12,
      minutes_high: 33,
      card_identity: { label, mbr_signature: who.mbr, fat_serial: who.serial, size_bytes: who.size, partition_start: 31_259_131_904, partition_bytes: MOCK_PARTITION_BYTES },
      console: { fingerprint: who.console, keys_source: "card_file" },
      firmware_version: "23.5.0",
      reason,
      existing: forCard(label, list(label).images),
      plan_hash: "c0ffee1234abcd56",
      plan_line: `Back up the emuMMC of card:${label} (31.3 GB, kept on its own partition) to ${MOCK_FOLDER}: one image file of 31.3 GB, copied read-only and checked afterwards.`,
      summary: "Nothing was written.",
      next: enough ? "Nothing was written." : "There is not enough free space on this computer.",
    };
  };

  const add = (label: string, reason: BackupReason): EmummcBackup => {
    counter += 1;
    const who = identityOf(label);
    const stamp = `20261202-1${String(counter).padStart(5, "0")}`;
    const id = `emummc-${label}-${stamp}`;
    const m = manifest(id, { label, console: who.console, created: "2026-12-02T10:00:00Z", reason, verified_at: "2026-12-02T10:30:00Z" });
    items = [image(id, m), ...items];
    return { card: `card:${label}`, outcome: "backed_up", image: `${MOCK_FOLDER}/${id}.img`, checksum_file: `${MOCK_FOLDER}/${id}.img.sha256`, manifest_file: `${MOCK_FOLDER}/${id}.img.manifest.json`, manifest: m, verified: true, copy_seconds: 790, verify_seconds: 310, summary: "The emuMMC is backed up, read back and checked.", next: "Keep the card as it is." };
  };

  const find = (path: string) => items.find((i) => i.path === path);

  const verify = (path: string): EmummcBackupVerify => {
    const found = find(path);
    const m = found?.manifest ?? null;
    const when = "2026-12-02T11:00:00Z";
    if (m && found) {
      const updated = { ...m, verified_at: when, check_failed_at: null };
      items = items.map((i) => (i.path === path ? { ...i, manifest: updated, verified: "verified" } : i));
      return { image: path, outcome: "match", bytes: m.image.bytes, sha256: m.image.sha256, recorded_sha256: m.image.sha256, verified_at: when, manifest: updated, seconds: 300, summary: "It matches what was recorded: it is intact.", next: "Nothing was changed except the record's check date." };
    }
    return { image: path, outcome: "unrecorded", bytes: found?.bytes ?? 0, sha256: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4", recorded_sha256: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4", verified_at: null, manifest: null, seconds: 300, summary: "It has no record.", next: "Add a record to this backup." };
  };

  const record = (path: string): EmummcBackupRecord => {
    const found = find(path);
    const id = (found?.file_name ?? "backup.img").replace(/\.img$/, "");
    const m: BackupManifest = { format: 1, id, created: found?.modified ?? "2026-11-25T14:46:57Z", app_version: "0.9.0", reason: "manual", source: { label: null, mbr_signature: null, fat_serial: null, size_bytes: null, partition_start: null, partition_bytes: null }, console: { fingerprint: null, keys_source: null }, emummc: { kind: null, bytes: null }, firmware_version: "21.2.0", image: { file: `${id}.img`, bytes: found?.bytes ?? MOCK_PARTITION_BYTES, sha256: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" }, verified_at: found?.checksum === "file" ? "2026-12-02T11:30:00Z" : null, check_failed_at: null };
    items = items.map((i) => (i.path === path ? { ...i, record: "present", manifest: m, verified: m.verified_at ? "verified" : "not_checked" } : i));
    return { image: path, outcome: "recorded", manifest: m, matched_checksum_file: found?.checksum === "file", seconds: 300, summary: "A record was added.", next: "Verify it from time to time." };
  };

  return { list, plan, add, verify, record, find, noEmummc };
}

export type MockRepository = ReturnType<typeof createMockRepository>;

/** The backup's work: the bytes copied, then the bytes read back. */
export function mockBackupBeats(): JobProgress[] {
  const total = MOCK_PARTITION_BYTES;
  const gib = (n: number) => (n / 2 ** 30).toFixed(1);
  const copy = [0.05, 0.35, 0.7, 1].map((f) => ({ stage: "backup_copy", message: `Copying the emuMMC: ${gib(total * f)} GiB of ${gib(total)} GiB`, done: Math.round(total * f), total }));
  const check = [0.3, 0.8, 1].map((f) => ({ stage: "backup_verify", message: `Checking the backup: ${gib(total * f)} GiB of ${gib(total)} GiB`, done: Math.round(total * f), total }));
  return [...copy, ...check];
}

/** The progress of a verify or a record (one stage). */
export function mockCheckBeats(stage: "backup_verify" | "backup_record"): JobProgress[] {
  const total = MOCK_PARTITION_BYTES;
  return [0.3, 0.7, 1].map((f) => ({ stage, message: "Reading the backup", done: Math.round(total * f), total }));
}

const PLAN_HASH = "5b7bcd91aa7099cd";

const SAFETY = "Before the first byte is written, the app saves the old bytes of every place it will change to a safety copy on this computer, so the card can be put back exactly as it was.";

function sentence(m: BackupManifest | null, label: string): string {
  const who = identityOf(label);
  if (!m) return `This backup has no record of where it came from; you are about to replace the emuMMC on card ${label} (console ${who.console}).`;
  const from = m.console.fingerprint ? `console ${m.console.fingerprint}` : "a console the app could not identify";
  return `This backup came from ${from} on card ${m.source.label ?? "a card the app did not record"}; you are about to replace the emuMMC on card ${label} (console ${who.console}).`;
}

/** What the comparison found, in the engine's own JSON, with the guard the engine would add. */
export function mockRestorePlan(card: string, found: EmummcBackupImage | undefined, path: string): EmummcRestore {
  const label = card.replace(/^card:/, "");
  const m = found?.manifest ?? null;
  const cls = guardOf(m, label);
  const who = identityOf(label);
  const checksum = found?.checksum ?? "absent";
  return {
    card,
    image: path,
    outcome: "planned",
    dry_run: true,
    image_bytes: MOCK_PARTITION_BYTES,
    checksum: { status: checksum === "file" ? "match" : "absent", file: checksum === "file" ? `${path}.sha256` : null, recorded: checksum === "file" ? "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" : null, actual: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" },
    bytes_compared: MOCK_PARTITION_BYTES,
    compared_seconds: 769,
    ranges_to_write: 401,
    bytes_to_write: 4_294_967_296,
    card_version: "23.5.0",
    image_version: m?.firmware_version ?? "21.2.0",
    versions_note: "",
    plan_hash: PLAN_HASH,
    plan_line: "Put the emuMMC back from the backup: 401 areas differ.",
    warning: "Everything done in the emuMMC since the backup was made is replaced.",
    guard: {
      identity: cls,
      layout: "ok",
      strong_confirmation: cls !== "match",
      confirm_name: label,
      sentence: sentence(m, label),
      reason: cls === "match" ? "Same card, same console." : cls === "different_console" ? "The console codes differ: this backup is from another console." : cls === "different_card" ? "The same console, but not the same card." : m ? "The backup's record has no console code, so the app cannot tell which console it belongs to." : "There is no record of where this backup came from.",
      record: m ? "present" : "absent",
      backup: m ? { id: m.id, created: m.created, reason: m.reason, card_label: m.source.label, console: m.console.fingerprint, firmware_version: m.firmware_version, verified_at: m.verified_at } : null,
      target: { label, console: who.console, keys_source: "card_file" },
    },
    safety_copy: SAFETY,
    undo_file: null,
    undo_confirm: null,
    undo_command: null,
    verified: null,
    summary: "Nothing was written.",
    next: "Nothing was written.",
  };
}

export const MOCK_RESTORE_HASH = PLAN_HASH;

/** The comparison's progress: the engine's bytes done and total, one event per 512 MiB (a few of them here). */
export function mockCompareBeats(): JobProgress[] {
  const total = MOCK_PARTITION_BYTES;
  const message = (done: number) => `Comparing the card with the image: ${(done / 2 ** 30).toFixed(1)} GiB of ${(total / 2 ** 30).toFixed(1)} GiB`;
  return [0.05, 0.3, 0.62, 0.9, 1].map((f) => ({ stage: "compare", message: message(Math.round(total * f)), done: Math.round(total * f), total }));
}

/** The confirmed restore: written, read back and equal to the backup, with the undo file. */
export function mockRestoreApplied(plan: EmummcRestore): EmummcRestore {
  return {
    ...plan,
    outcome: "applied",
    dry_run: false,
    undo_file: `${MOCK_FOLDER}/deltas/undo-20261201-141332-emummc-restore.delta`,
    undo_confirm: "0f1e2d3c4b5a6978",
    undo_command: null,
    verified: { ranges_checked: plan.ranges_to_write, bytes_checked: plan.bytes_to_write, ok: true, first_difference: null },
    summary: "The emuMMC now holds the backup image.",
    next: "Eject the card, put it back in the console and start it through Hekate.",
  };
}

/** The work after the confirmation: the comparison once more, the delta, the write (not stoppable), the read-back. */
export function mockApplyBeats(plan: EmummcRestore): JobProgress[] {
  const total = plan.bytes_to_write;
  return [
    ...mockCompareBeats(),
    { stage: "build", message: "Preparing the change: 1.0 GiB of 4.0 GiB", done: Math.round(total / 4), total },
    { stage: "build", message: "Preparing the change: 4.0 GiB of 4.0 GiB", done: total, total },
    { stage: "restore_write", message: "Writing the card (every changed area is saved first)" },
    { stage: "restore_verify", message: "Checking what was written: 2.0 GiB of 4.0 GiB", done: Math.round(total / 2), total },
    { stage: "restore_verify", message: "Checking what was written: 4.0 GiB of 4.0 GiB", done: total, total },
  ];
}

/** The refusal of a layout that does not fit, in the engine's three parts. */
export function mockLayoutRefusal(layout: "missing" | "size_differs" | "type_differs", card: string): { detail: string; hint: string; stillSafe: string } {
  const stillSafe = "Nothing was written to any card, and nothing on the console's own storage was touched.";
  if (layout === "missing") {
    return { detail: `${card} does not have an emuMMC to put this backup onto. A backup can only go back to where an emuMMC already is: making a new emuMMC partition is a separate job that can erase what is on the card, so it is not done here.`, hint: "To use this card, make an emuMMC on it with Hekate on the console first (that can erase the card's other data, so copy what matters first), or choose a card that already has one. The backup itself is untouched.", stillSafe };
  }
  if (layout === "size_differs") {
    return { detail: `The emuMMC of ${card} is 31.3 GiB but this backup is of an emuMMC of 15.0 GiB, so it does not fit exactly and is not put on the card.`, hint: "Use a backup made from this card's own emuMMC, or a card whose emuMMC is the same size. Nothing is resized here.", stillSafe };
  }
  return { detail: `${card} keeps its emuMMC on its own partition, but this backup is of an emuMMC kept as files, so it is not put on the card.`, hint: "Use a backup made from the same kind of emuMMC as the card has.", stillSafe };
}
