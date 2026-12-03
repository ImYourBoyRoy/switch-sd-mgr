// ./src/api/mockStorage.ts
/**
 * Made-up storage for the mock engine (`?mock=1`, tests, the browser preview): what the app keeps, in the engine's own shape, with a small copy of its
 * rules (a plan names exactly what goes, the plan hash must match, the newest copy of every card is always kept, the backups are never freed). The real
 * engine does all of this on the real folders; this is only what the screens are shown and tested against.
 */
import { UiErrorException } from "./gamesApi";
import type { FreeableId, StorageEntry, StorageItem, StorageOutcome, StoragePlan, StorageRequest, StorageSettings, StorageSettingsChange, StorageStatus } from "./storageTypes";

const MB = 1_000_000;
const GB = 1_000_000_000;
const DAY = 86_400;
const NOW = 1_795_900_000;

interface Copy {
  id: string;
  card: string | null;
  bytes: number;
  ageDays: number;
}

const UNDO: Copy[] = [
  { id: "emummc-firmware-SWITCHTEST-23.5.0-20261201-141228.delta", card: "SWITCHTEST", bytes: 296 * MB, ageDays: 1 },
  { id: "emummc-restore-SWITCHTEST-5b7bcd91-20261201-135526.delta", card: "SWITCHTEST", bytes: 4.3 * GB, ageDays: 1 },
  { id: "undo-20261127-194855-stencil-to-sd.delta", card: "SWITCHTEST", bytes: 172_032, ageDays: 5 },
  { id: "undo-20261127-091447-quest4.delta", card: "SWITCHTEST", bytes: 277 * MB, ageDays: 5 },
  { id: "undo-20261127-091236-quest-remove3.delta", card: "SWITCHTEST", bytes: 377_000, ageDays: 5 },
  { id: "undo-20261127-084808-quest3.delta", card: "SWITCHTEST", bytes: 277 * MB, ageDays: 6 },
  { id: "undo-20261127-081239-quest2.delta", card: "SWITCHTEST", bytes: 277 * MB, ageDays: 6 },
  { id: "undo-20261127-060602-quest.delta", card: "SWITCHTEST", bytes: 277 * MB, ageDays: 6 },
  { id: "emummc-restore-image-044aa02e-20261201-131812.delta", card: null, bytes: 301 * MB, ageDays: 1 },
  { id: "emummc-restore-image-044aa02e-20261201-122243.delta", card: null, bytes: 301 * MB, ageDays: 1 },
];

const RUNS: Copy[] = [
  { id: "20261201-062005-aec468a8", card: "SWITCHTEST", bytes: 120 * MB, ageDays: 1 },
  { id: "20261201-061616-65da3e51", card: "SWITCHTEST", bytes: 118 * MB, ageDays: 1 },
  { id: "20261129-155813-eaa7e3f8", card: "SWITCH2", bytes: 90 * MB, ageDays: 3 },
  { id: "20261129-155640-181104c5", card: "SWITCHTEST", bytes: 88 * MB, ageDays: 3 },
  { id: "20261129-070441-181104c5", card: "SWITCHTEST", bytes: 86 * MB, ageDays: 3 },
];

const DOWNLOADS = [
  { path: "downloads/md5-0a736fce", bytes: 210 * MB, ageDays: 41 },
  { path: "downloads/ebdc6af4", bytes: 120 * MB, ageDays: 33 },
  { path: "downloads/e77da77f", bytes: 51 * MB, ageDays: 3 },
];
const STAGE = [
  { path: "stage/181104c531c2ca9d", bytes: 280 * MB, ageDays: 3 },
  { path: "stage/65da3e51dbf40316", bytes: 270 * MB, ageDays: 2 },
  { path: "stage/boot-a7eed6d2783b4e8e", bytes: 101 * MB, ageDays: 1 },
];

const HOME = "/home/you";

function keepFlags(list: Copy[], keep: number): Map<string, string | null> {
  const out = new Map<string, string | null>();
  const groups = new Map<string, Copy[]>();
  for (const c of list) groups.set(c.card ?? "(an image file)", [...(groups.get(c.card ?? "(an image file)") ?? []), c]);
  for (const group of groups.values()) {
    [...group]
      .sort((a, b) => a.ageDays - b.ageDays || (a.id < b.id ? 1 : -1))
      .forEach((c, index) => out.set(c.id, index === 0 ? "The newest copy of this card is always kept." : index < keep ? `One of the newest ${keep} copies of this card.` : null));
  }
  return out;
}

export function createStorageMock(delay: (ms: number) => Promise<void>) {
  let settings: StorageSettings = { autoFree: true, downloadsDays: 30, keepPerCard: 5, lastAutoRun: null };
  let downloads = [...DOWNLOADS];
  let stage = [...STAGE];
  let undo = [...UNDO];
  let runs = [...RUNS];
  let caches = true;
  let names = true;
  const sum = (rows: Array<{ bytes: number }>) => rows.reduce((n, r) => n + r.bytes, 0);

  const entries = (list: Copy[]): StorageEntry[] => {
    const flags = keepFlags(list, settings.keepPerCard);
    return list.map((c) => ({ id: c.id, card: c.card, bytes: c.bytes, created: NOW - c.ageDays * DAY, keep: flags.get(c.id) !== null, whyKept: flags.get(c.id) ?? null }));
  };
  const freeBytes = (list: Copy[]) => entries(list).filter((e) => !e.keep).reduce((n, e) => n + e.bytes, 0);

  const items = (): StorageItem[] => [
    { id: "downloads", folder: `${HOME}/.cache/switch-sd-mgr/care/downloads`, bytes: sum(downloads), files: downloads.length * 3, newest: NOW - Math.min(...downloads.map((d) => d.ageDays), 0) * DAY, freeable: true, wouldFree: sum(downloads), partial: false, entries: [], biggest: [] },
    { id: "stage", folder: `${HOME}/.cache/switch-sd-mgr/care/stage`, bytes: sum(stage), files: stage.length * 40, newest: NOW - DAY, freeable: true, wouldFree: sum(stage.slice(0, 2)), partial: false, entries: [], biggest: [] },
    { id: "app_caches", folder: `${HOME}/.cache/switch-sd-mgr`, bytes: caches ? 17 * MB : 0, files: caches ? 4200 : 0, newest: NOW, freeable: true, wouldFree: caches ? 17 * MB : 0, partial: false, entries: [], biggest: [] },
    { id: "names_db", folder: `${HOME}/.cache/switch-sd-mgr/title-names.json`, bytes: names ? 4 * MB : 0, files: names ? 1 : 0, newest: NOW - 2 * DAY, freeable: true, wouldFree: names ? 4 * MB : 0, partial: false, entries: [], biggest: [] },
    { id: "undo_files", folder: `${HOME}/switch-sd-backups/deltas`, bytes: sum(undo), files: undo.length, newest: NOW - DAY, freeable: true, wouldFree: freeBytes(undo), partial: false, entries: entries(undo), biggest: [] },
    { id: "saved_runs", folder: `${HOME}/switch-sd-backups/care`, bytes: sum(runs), files: runs.length * 6, newest: NOW - DAY, freeable: true, wouldFree: freeBytes(runs), partial: false, entries: entries(runs), biggest: [] },
    {
      id: "backups",
      folder: `${HOME}/switch-sd-backups`,
      bytes: 61.2 * GB,
      files: 9,
      newest: NOW - 6 * DAY,
      freeable: false,
      wouldFree: 0,
      partial: false,
      entries: [],
      biggest: [
        { name: "emummc-sdc2-20261125-144657-BEFORE-firmware.img", bytes: 31.1 * GB },
        { name: "rehearsal", bytes: 30 * GB },
        { name: "fat-repair-20261125-225458", bytes: 80 * MB },
      ],
    },
  ];

  const statusNow = (): StorageStatus => {
    const list = items();
    return { items: list, totalBytes: sum(list), settings: { ...settings } };
  };

  const planFor = (request: StorageRequest): StoragePlan => {
    const remove: StoragePlan["remove"] = [];
    const kept: StoragePlan["kept"] = [];
    const item = request.item;
    const cache = `${HOME}/.cache/switch-sd-mgr/care`;
    if (item === "downloads") {
      for (const d of downloads) {
        if (request.olderThanDays === undefined || d.ageDays >= request.olderThanDays) remove.push({ path: `${cache}/${d.path}`, bytes: d.bytes, why: "A download; it is fetched again when needed." });
        else kept.push({ path: `${cache}/${d.path}`, why: `It is newer than ${request.olderThanDays} days.` });
      }
    } else if (item === "stage") {
      stage.forEach((s, i) => {
        if (i < 2) remove.push({ path: `${cache}/${s.path}`, bytes: s.bytes, why: "Prepared files of a plan nothing waits for." });
        else kept.push({ path: `${cache}/${s.path}`, why: "A plan that is waiting to be applied still needs it." });
      });
    } else if (item === "app_caches") {
      if (caches) remove.push({ path: `${HOME}/.cache/switch-sd-mgr/icons`, bytes: 16 * MB, why: "A cache; it is rebuilt when needed." }, { path: `${HOME}/.cache/switch-sd-mgr/controls`, bytes: MB, why: "A cache; it is rebuilt when needed." });
    } else if (item === "names_db") {
      if (names) remove.push({ path: `${HOME}/.cache/switch-sd-mgr/title-names.json`, bytes: 4 * MB, why: "The list of game names; it is fetched again when needed." });
    } else {
      const list = item === "undo_files" ? undo : runs;
      const keep = request.keep ?? settings.keepPerCard;
      const flags = keepFlags(list, keep);
      const root = item === "undo_files" ? `${HOME}/switch-sd-backups/deltas` : `${HOME}/switch-sd-backups/care`;
      for (const c of list) {
        const why = flags.get(c.id);
        if (why === null) remove.push({ path: `${root}/${c.id}`, bytes: c.bytes, why: `An older copy of ${c.card ?? "an image file"}: more than the newest ${keep}.` });
        else kept.push({ path: `${root}/${c.id}`, why: why ?? "" });
      }
    }
    const bytes = remove.reduce((n, r) => n + r.bytes, 0);
    return { item, planHash: `storage-${item}-${request.olderThanDays ?? "all"}-${request.keep ?? settings.keepPerCard}-${remove.length}-${bytes}`, remove, kept, bytes, files: remove.length, nothingToDo: remove.length === 0 };
  };

  return {
    async storageStatus(): Promise<StorageStatus> {
      await delay(1);
      return statusNow();
    },
    async storagePlan(request: StorageRequest): Promise<StoragePlan> {
      await delay(1);
      return planFor(request);
    },
    async storageFree(request: StorageRequest, confirm: string): Promise<StorageOutcome> {
      await delay(1);
      const plan = planFor(request);
      if (confirm !== plan.planHash) throw new UiErrorException({ kind: "storage_stale", detail: "The folder is not as it was when the list was made." });
      const gone = new Set(plan.remove.map((r) => r.path.split("/").pop()));
      const item = request.item as FreeableId;
      if (item === "downloads") downloads = downloads.filter((d) => !gone.has(d.path.split("/").pop()));
      else if (item === "stage") stage = stage.filter((s) => !gone.has(s.path.split("/").pop()));
      else if (item === "app_caches") caches = false;
      else if (item === "names_db") names = false;
      else if (item === "undo_files") undo = undo.filter((c) => !gone.has(c.id));
      else runs = runs.filter((c) => !gone.has(c.id));
      return { item, removed: plan.remove.length, freedBytes: plan.bytes, failed: [] };
    },
    async storageSettings(change: StorageSettingsChange): Promise<StorageSettings> {
      await delay(1);
      if (change.downloadsDays !== undefined && (change.downloadsDays < 1 || change.downloadsDays > 365)) throw new UiErrorException({ kind: "storage_failed", detail: "Pick a number from 1 to 365." });
      if (change.keepPerCard !== undefined && (change.keepPerCard < 1 || change.keepPerCard > 50)) throw new UiErrorException({ kind: "storage_failed", detail: "Pick a number from 1 to 50." });
      settings = { ...settings, ...(change.autoFree !== undefined ? { autoFree: change.autoFree } : {}), ...(change.downloadsDays !== undefined ? { downloadsDays: change.downloadsDays } : {}), ...(change.keepPerCard !== undefined ? { keepPerCard: change.keepPerCard } : {}) };
      return { ...settings };
    },
  };
}
