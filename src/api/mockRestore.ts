// ./src/api/mockRestore.ts
/**
 * Made-up answers for "Put my emuMMC back from a backup" on the mock engine (`?mock=1`, tests): the backup images the engine would list (one that fits
 * with its checksum file, one that fits without one, one of another card's size), the read-only comparison with its bytes, and the confirmed restore
 * with the read-back and the undo file. Names and sizes are invented in the shape of the real ones.
 */
import type { EmummcBackupImage, EmummcBackups, EmummcRestore } from "./restoreTypes";
import type { JobProgress } from "./types";

const FOLDER = "/home/me/switch-sd-backups";
/** The size of the made-up card's emuMMC partition (the real one is 31305236480 bytes). */
export const MOCK_PARTITION_BYTES = 31_305_236_480;

export function mockBackups(kind: "several" | "none" | "nofit" = "several"): EmummcBackups {
  const fits = kind !== "nofit";
  const all: EmummcBackupImage[] = [
    { path: `${FOLDER}/emummc-sdc2-20261125-144657-BEFORE-firmware.img`, file_name: "emummc-sdc2-20261125-144657-BEFORE-firmware.img", bytes: MOCK_PARTITION_BYTES, modified: "2026-11-25T14:46:57Z", checksum: "file", fits },
    { path: `${FOLDER}/emummc-sdc2-20261120-091200.img`, file_name: "emummc-sdc2-20261120-091200.img", bytes: MOCK_PARTITION_BYTES, modified: "2026-11-20T09:12:00Z", checksum: "absent", fits },
    { path: `${FOLDER}/emummc-small-card.img`, file_name: "emummc-small-card.img", bytes: 15_032_385_536, modified: "2026-10-02T18:30:00Z", checksum: "file", fits: false },
  ];
  const images = kind === "none" ? [] : all;
  return { folder: FOLDER, images, card_partition_bytes: MOCK_PARTITION_BYTES, summary: images.length === 0 ? `No backup images (.img) were found in ${FOLDER}.` : `${images.length} backup images were found in ${FOLDER}.` };
}

const PLAN_HASH = "5b7bcd91aa7099cd";

/** What the comparison found, in the engine's own JSON. */
export function mockRestorePlan(card: string, image: string, checksum: "file" | "absent"): EmummcRestore {
  return {
    card,
    image,
    outcome: "planned",
    dry_run: true,
    image_bytes: MOCK_PARTITION_BYTES,
    checksum: { status: checksum === "file" ? "match" : "absent", file: checksum === "file" ? `${image}.sha256` : null, recorded: checksum === "file" ? "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" : null, actual: "7ed26149d2a1c0f5b6c8a7e1f9d3b4a2c6e8f0a1b3d5c7e9f1a2b4c6d8e0f2a4" },
    bytes_compared: MOCK_PARTITION_BYTES,
    compared_seconds: 769,
    ranges_to_write: 401,
    bytes_to_write: 4_294_967_296,
    card_version: "23.5.0",
    image_version: "21.2.0",
    versions_note: "",
    plan_hash: PLAN_HASH,
    plan_line: "Put the emuMMC back from the backup: 401 areas differ.",
    warning: "Everything done in the emuMMC since the backup was made is replaced.",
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
export function mockCompareBeats(again: boolean): JobProgress[] {
  const total = MOCK_PARTITION_BYTES;
  const message = (done: number) => `Comparing the card with the image: ${(done / 2 ** 30).toFixed(1)} GiB of ${(total / 2 ** 30).toFixed(1)} GiB`;
  return [0.05, 0.3, 0.62, 0.9, 1].map((f) => ({ stage: again ? "compare" : "compare", message: message(Math.round(total * f)), done: Math.round(total * f), total }));
}

/** The confirmed restore: written, read back and equal to the backup, with the undo file. */
export function mockRestoreApplied(plan: EmummcRestore): EmummcRestore {
  return {
    ...plan,
    outcome: "applied",
    dry_run: false,
    undo_file: `${FOLDER}/deltas/undo-20261201-141332-emummc-restore.delta`,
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
    ...mockCompareBeats(true),
    { stage: "build", message: "Preparing the change: 1.0 GiB of 4.0 GiB", done: Math.round(total / 4), total },
    { stage: "build", message: "Preparing the change: 4.0 GiB of 4.0 GiB", done: total, total },
    { stage: "restore_write", message: "Writing the card (every changed area is saved first)" },
    { stage: "restore_verify", message: "Checking what was written: 2.0 GiB of 4.0 GiB", done: Math.round(total / 2), total },
    { stage: "restore_verify", message: "Checking what was written: 4.0 GiB of 4.0 GiB", done: total, total },
  ];
}
