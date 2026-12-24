// ./src/api/mockCare.ts
/**
 * Made-up card-care answers for the mock engine (`?mock=1`, tests): four cards (a Switch card with things to update, an empty card, the main
 * card that is look-only, a payload dongle), the status of each in the engine's own JSON shape, a scripted progress for the loading strip, and
 * icons drawn as small abstract pictures (real ones come out of the app files). All names are made up or are the public apps' own names.
 */
import type { CardStatus, CareApp, CareCard, CareCardsView, CareKind, IconRequest, IconView, OnlineState, StartUpItem } from "./careTypes";
import type { CardInfo, JobProgress } from "./types";
import { t } from "../i18n";

/** `updates`: Atmosphere and two apps are behind; `current`: nothing to do; `mixed`: as `updates`, and Hekate's own copies are new while its menu and an old copy are not (the owner's card, 2026-12-02). */
export type CareScenario = "updates" | "current" | "mixed";
export type CareOnline = "ok" | "limited" | "offline";

function kindOf(card: CardInfo): CareKind {
  if (card.role === "rcm_loader") return "rcm_loader";
  if (card.label === "NEWCARD") return "blank";
  return "switch_card";
}

/** `current`: the card was brought up to date (a change was applied, or the scenario is "current"), so what is ON it is the newer Atmosphere. */
export function mockCareCard(card: CardInfo, now: string, current = false, emummc = true): CareCard {
  // A blank card that was set up (its change was applied) is a Switch card from then on, like the real card after Atmosphere is on it.
  const kind = current && kindOf(card) === "blank" ? "switch_card" : kindOf(card);
  const main = card.reason === "main";
  const switchy = kind === "switch_card";
  return {
    id: `card:${card.label}`,
    label: card.label,
    device: card.id === "card-test" ? "/dev/sdb" : card.id === "card-main" ? "/dev/sdc" : card.id === "card-switch2" ? "/dev/sde" : "/dev/sdd",
    mount: `/run/media/me/${card.label}`,
    size_bytes: card.sizeBytes,
    total_bytes: card.sizeBytes * 0.93,
    free_bytes: card.freeBytes,
    role: main ? "main_card" : card.role === "rcm_loader" ? "rcm_loader" : "test_card",
    kind,
    evidence: switchy ? ["atmosphere_folder", "hekate_folder", "hbmenu", "emummc_partition"] : [],
    is_main: main,
    writable: card.writable,
    writable_reason: main ? "main_card" : card.role === "rcm_loader" ? "payload_dongle" : null,
    readable: true,
    facts: switchy
      ? {
          atmosphere: { folder: true, package3: true, version: current ? "1.12.2" : "1.12.1", supports_up_to: "23.0.1", read_from: "package3_header" },
          hekate: { folder: true, present: true, version: "6.5.5", read_from: "payload_header" },
          hbmenu: true,
          emummc: card.id === "card-switch2" ? { kind: "files", enabled: true, files: { parts: 8, segment_bytes: 4_261_412_864, storage_bytes: 31_268_536_320 }, nintendo_present: false, can: ["list_games", "install_games", "update_system", "restore_image"] } : emummc ? { kind: "partition", enabled: true } : null,
          firmware_folder: { present: false, nca_files: 0, bytes: 0 },
          games:
            card.id === "card-switch2"
              ? { home: "sysnand", can_list: true, can_change: false, can_install: true, emummc_usable: true, emummc_nintendo_present: false, sysnand_files: 394, sysnand_bytes: 177_623_769_088, why: { what_happened: "These games live in your console's own storage.", still_safe: "This app can show them but cannot change them, and nothing on the card was touched.", what_to_do: "Use the console's Manage Software to remove or update them. You can still add games to the emuMMC on this card." } }
              : { home: "emummc", can_list: true, can_change: true, can_install: true, emummc_usable: emummc, emummc_nintendo_present: true, sysnand_files: 0, sysnand_bytes: 0, why: null },
          keys_source: card.id === "card-switch2" ? "card_file" : "workspace",
          console_fingerprint: card.id === "card-switch2" ? "4D2B-A07E-91C3-5BF2" : "7F3A-9C21-04D8-B3E6",
        }
      : null,
    looked_at: now,
  };
}

export function mockCareCards(cards: CardInfo[], now: string, isCurrent: (label: string) => boolean = () => false, emummc = true): CareCardsView {
  return {
    looked_at: now,
    write_lock: { main_card_write_allowed: false, main_card_label: "SWITCH SD", note: "The main card is shown and read, never changed: this app does not write it while it is being tested." },
    cards: cards.map((c) => mockCareCard(c, now, isCurrent(c.label), emummc)),
  };
}

type Draft = Omit<CareApp, "icon" | "left_alone" | "reason" | "origins" | "tracked_by" | "recommended" | "summary" | "category" | "author" | "license" | "project_url" | "kind" | "latest" | "installed"> & {
  kind?: CareApp["kind"];
  have?: string | null;
  latest?: string | null;
  /** The day the newest version came out (a date or an RFC 3339 time), as the engine reports it: absent for an app with no date. */
  updated?: string;
  summary: string;
  category?: string;
  author?: string;
  license?: string;
  path?: string;
  catalogue?: string;
  tracked?: "record" | "libget";
};

const ORIGIN = (name: string | undefined) => (name ? [{ kind: "builtin" as const, name: null }, { kind: "appstore" as const, name }] : [{ kind: "builtin" as const, name: null }]);

function app(draft: Draft): CareApp {
  const installed = draft.status !== "not_installed" && draft.status !== "by_hand" ? { version: draft.have ?? null, read_from: draft.have ? (draft.tracked ?? "nro") : "title_id", path: draft.path ?? null } : draft.status === "by_hand" ? { version: draft.have ?? null, read_from: "nro", path: draft.path ?? null } : null;
  const latest = draft.latest ? { version: draft.latest, from: draft.catalogue ? ("appstore" as const) : ("github" as const), updated: draft.updated ?? null } : null;
  const letter = draft.name.replace(/[^A-Za-z0-9]/g, "").charAt(0).toUpperCase() || "?";
  const message = (() => {
    switch (draft.status) {
      case "behind":
        return `${draft.name} is ${draft.have ?? ""} on the card; ${draft.latest ?? ""} is the newest.`;
      case "current":
        return `${draft.name} ${draft.have ?? ""} is the newest version.`;
      case "not_installed":
        return `${draft.name} is not on this card.`;
      case "different":
        return `${draft.name} is ${draft.have ?? ""} on the card and ${draft.latest ?? ""} in the list; they cannot be ordered.`;
      case "version_unknown":
        return `${draft.name} is on the card, but its version cannot be read from its files.`;
      case "by_hand":
        return `${draft.name} is on the card, but it is not in any list this app knows.`;
      case "ahead":
        return `${draft.name} ${draft.have ?? ""} is newer than the newest version in the lists (${draft.latest ?? ""}).`;
      default:
        return draft.name;
    }
  })();
  const code = { behind: "update_ready", current: "up_to_date", not_installed: "not_on_card", different: "version_differs", version_unknown: "version_unreadable", by_hand: "by_hand", latest_unknown: "latest_unknown", ahead: "newer_than_list" }[draft.status];
  const hasFile = installed?.path != null;
  return {
    id: draft.id,
    name: draft.name,
    summary: draft.summary,
    category: draft.category ?? "tool",
    author: draft.author ?? null,
    license: draft.license ?? null,
    project_url: null,
    kind: draft.kind ?? "app",
    status: draft.status,
    installed,
    latest,
    origins: draft.status === "by_hand" ? [{ kind: "file", name: null }] : ORIGIN(draft.catalogue),
    tracked_by: draft.tracked ?? null,
    recommended: draft.status !== "by_hand",
    left_alone: false,
    icon: hasFile ? { kind: "nro", path: installed?.path ?? null, name: draft.catalogue ?? null, letter } : draft.catalogue ? { kind: "catalog", path: null, name: draft.catalogue, letter } : { kind: "monogram", path: null, name: null, letter },
    reason: { code, message },
  };
}

const APPS_UPDATES: Draft[] = [
  { id: "sys_patch", name: "sys-patch", summary: "Keeps your games starting after updates", status: "behind", kind: "module", have: "1.6.2", latest: "1.6.3", updated: "2026-01-26", tracked: "record" },
  { id: "ultrahand_overlay", name: "Ultrahand", summary: "A menu for overlays", status: "behind", kind: "overlay", have: "2.5.3", latest: "2.5.4", updated: "2026-02-03T09:14:00Z", path: "switch/.overlays/ovlmenu.ovl", catalogue: "ultrahand" },
  { id: "jksv", name: "JKSV", summary: "Back up your save files", status: "different", have: "2023-01-01", latest: "20240501", updated: "2024-05-01", path: "switch/JKSV/JKSV.nro", catalogue: "JKSV" },
  { id: "sys_clk", name: "sys-clk", summary: "Set the speed of the console", status: "version_unknown", kind: "module", latest: "2.0.1", updated: "2025-09-12", catalogue: "sys-clk" },
  { id: "checkpoint", name: "Checkpoint", summary: "Save manager", status: "current", have: "3.9.0", latest: "3.9.0", updated: "2024-11-06", path: "switch/Checkpoint/Checkpoint.nro", catalogue: "Checkpoint" },
  { id: "dbi", name: "DBI", summary: "Install games from your computer or a folder", status: "current", have: "810", latest: "810", path: "switch/DBI/DBI.nro" },
  { id: "ftpd", name: "ftpd", summary: "Move files over your network", status: "current", have: "3.2.1", latest: "3.2.1", updated: "2025-03-18", path: "switch/ftpd/ftpd.nro", catalogue: "ftpd" },
  { id: "nx_shell", name: "NX-Shell", summary: "Browse the files on the card", status: "current", have: "4.2.1", latest: "4.2.1", updated: "2023-08-30", path: "switch/NX-Shell/NX-Shell.nro", catalogue: "NX-Shell" },
  { id: "tesla_menu", name: "Tesla Menu", summary: "Overlay menu", status: "current", kind: "overlay", have: "1.2.3", latest: "1.2.3", updated: "2025-06-02", path: "switch/.overlays/ovlmenu.ovl", catalogue: "tesla-menu" },
  { id: "emuiibo", name: "emuiibo", summary: "Pretend to be an amiibo", status: "current", kind: "module", have: "1.1.2", latest: "1.1.2", updated: "2024-12-24", tracked: "libget", catalogue: "emuiibo" },
  { id: "appstore_nx", name: "Homebrew App Store", summary: "Get more homebrew apps", status: "ahead", have: "2.1.0", latest: "2.0.2", updated: "2025-04-09", path: "switch/appstore/appstore.nro", catalogue: "appstore" },
  { id: "sphaira", name: "sphaira", summary: "A friendlier menu for your apps", status: "not_installed", latest: "1.1.1", updated: "2026-01-26", catalogue: "sphaira" },
  { id: "goldleaf", name: "Goldleaf", summary: "Install packages from the card", status: "not_installed", latest: "1.2.1", updated: "2025-10-14", catalogue: "Goldleaf" },
  { id: "lockpick_rcm", name: "Lockpick RCM", summary: "Copy your own keys from your console", status: "not_installed" },
  { id: "awoo", name: "Awoo Installer", summary: "Install games over the network", status: "not_installed", latest: "1.3.0", updated: "2024-07-21", catalogue: "awoo-installer" },
  { id: "file:switch/mytool/mytool.nro", name: "My Tool", summary: "by me", status: "by_hand", have: "0.1", path: "switch/mytool/mytool.nro" },
];

/**
 * The owner's SWITCH2 keeps several apps loose in `switch/` (the old layout) while their newest packages keep each in a folder of its own: the engine moves the ones
 * whose old file it can prove is the same app, and leaves out (and says so once) the one it cannot.
 */
const APPS_FLAT_LAYOUT: Draft[] = [
  { id: "checkpoint", name: "Checkpoint", summary: "Save manager", status: "behind", have: "3.10.1", latest: "5.3.0", path: "switch/Checkpoint.nro", catalogue: "Checkpoint" },
  { id: "moonlight_switch", name: "Moonlight", summary: "Stream games from your computer", status: "behind", have: "1.3.4", latest: "1.5.0", path: "switch/Moonlight-Switch.nro", catalogue: "Moonlight-Switch" },
  { id: "themezer_nx", name: "Themezer-NX", summary: "Get themes for the Home Menu", status: "behind", have: "2.0.2", latest: "3.3.1", path: "switch/themezer-nx.nro", catalogue: "themezer-nx" },
  { id: "switch_theme_injector", name: "NXThemes Installer", summary: "Install Home Menu themes", status: "behind", have: "2.8.2", latest: "nxt-3.0.2", path: "switch/NXThemesInstaller.nro", catalogue: "switch_theme_injector" },
  { id: "jksv", name: "JKSV", summary: "Back up your save files", status: "different", have: "2023-01-01", latest: "20240501", path: "switch/JKSV.nro", catalogue: "JKSV" },
  { id: "ftpd_classic", name: "ftpd classic", summary: "Move files over your network", status: "behind", have: "2.1", latest: "3.0", path: "switch/ftpd-classic.nro", catalogue: "ftpd-classic" },
];

function counts(items: CareApp[]) {
  const n = (...s: string[]) => items.filter((i) => s.includes(i.status)).length;
  return { current: n("current"), behind: n("behind"), not_installed: n("not_installed"), unknown: n("different", "version_unknown", "latest_unknown"), ahead: n("ahead"), by_hand: n("by_hand"), left_alone: 0 };
}

function online(kind: CareOnline, refresh: boolean): OnlineState {
  const base: OnlineState = { state: "cached", checked_at: null, age_seconds: 180, requests: 0, failed: 0, notes: [], message: "Not checked online this time; these answers were found 3 minutes ago. Look again to check.", limited_until: null, limited_host: null };
  if (kind === "limited") {
    const until = new Date(Date.now() + 52 * 60_000).toISOString();
    return { ...base, state: refresh ? "partial" : "cached", requests: refresh ? 3 : 0, failed: refresh ? 2 : 0, message: "GitHub is limiting requests from this computer. Try again later. Some answers are from the last time they could be read (3 hours ago).", age_seconds: 3 * 3600, limited_until: until, limited_host: "api.github.com" };
  }
  if (kind === "offline") return { ...base, state: "offline", requests: refresh ? 6 : 0, failed: refresh ? 6 : 0, message: "Could not reach the online sources, so the answers from the last time are shown (3 hours ago).", age_seconds: 3 * 3600 };
  return refresh ? { ...base, state: "checked", requests: 6, age_seconds: 0, message: "Checked online just now." } : base;
}

/** The firmware the mock engine put in a card's firmware folder (the made-up release is 238 files, 340 MB, like the real one). */
export const MOCK_FIRMWARE = { version: "23.5.0", files: 238, bytes: 340_438_016 };

/**
 * `placedFirmware`: the version of the firmware a change put in the card's firmware folder (the card's record names it). `leftAlone`: the ids the
 * card's record says to leave alone (the mock engine remembers them for the session): they are not counted as behind and carry `left_alone`. `taken`: the ids of apps a
 * confirmed removal took off the card (they read as not on the card until the removal is undone).
 */
export function mockCareStatus(card: CardInfo, scenario: CareScenario, deep: boolean, now: string, placedFirmware: string | null = null, emummc = true, leftAlone: ReadonlySet<string> = new Set(), taken: ReadonlySet<string> = new Set()): CardStatus {
  // A blank card whose set-up was applied reads as the Switch card it now is (the "current" scenario is what an applied change leaves behind).
  const care = mockCareCard(card, now, scenario === "current" && kindOf(card) === "blank", emummc);
  const current = scenario === "current" && care.kind === "switch_card" && !care.is_main;
  const blank = care.kind === "blank";
  const nothing = !(care.kind === "switch_card" || blank);
  // The owner's SWITCH2 has the old layout for a few apps (see `APPS_FLAT_LAYOUT`).
  const catalogueApps = card.id === "card-switch2" && !blank ? [...APPS_UPDATES.filter((a) => !APPS_FLAT_LAYOUT.some((f) => f.id === a.id)), ...APPS_FLAT_LAYOUT] : APPS_UPDATES;
  const rawApps = nothing ? [] : blank ? APPS_UPDATES.filter((a) => a.status !== "by_hand").map((a) => app({ ...a, status: "not_installed", have: undefined, path: undefined, tracked: undefined })) : catalogueApps.map((a) => (current && (a.status === "behind" || a.status === "different" || a.status === "version_unknown") ? app({ ...a, status: "current", have: a.latest ?? a.have }) : app(a)));
  // A thing the card's record says to leave alone is not counted as behind: its row keeps its state and says why.
  const apps = rawApps
    .map((a) => (taken.has(a.id) && a.installed ? { ...a, status: "not_installed" as const, installed: null, left_alone: false, tracked_by: null, reason: { code: "not_on_card", message: `${a.name} is not on this card.` } } : a))
    .map((a) => (leftAlone.has(a.id) && a.installed ? { ...a, left_alone: true } : a));
  const ams: StartUpItem = blank
    ? { status: "not_on_card", installed: null, latest: "1.12.2", supports_up_to: null, latest_supports_up_to: "23.5.0", left_alone: false }
    : { status: current ? "current" : "behind", installed: current ? "1.12.2" : "1.12.1", latest: "1.12.2", supports_up_to: current ? "23.5.0" : "23.0.1", latest_supports_up_to: "23.5.0", left_alone: leftAlone.has("atmosphere") };
  // The mixed state the owner's real card was in (2026-12-02): Hekate's own copies say 6.5.5, but the menu (Nyx 1.7.0) and an old copy in the main folder are the 6.3.1 release.
  // The engine judges every file, so the row is behind until the whole set agrees.
  const hekate: StartUpItem = blank
    ? { status: "not_on_card", installed: null, latest: "6.5.5", supports_up_to: null, latest_supports_up_to: "23.5.0", left_alone: false }
    : scenario !== "mixed" || current
      ? { status: "current", installed: "6.5.5", latest: "6.5.5", supports_up_to: "23.5.0", latest_supports_up_to: "23.5.0", left_alone: leftAlone.has("hekate"), set: { state: "current", proof: "versions", newest: "6.5.5", newest_nyx: "1.9.5", nyx: "1.9.5", oldest: "6.5.5", copies: 2, menu_checked: true, old: [] } }
      : {
          status: "behind",
          installed: "6.3.1",
          latest: "6.5.5",
          supports_up_to: null,
          latest_supports_up_to: "23.5.0",
          left_alone: leftAlone.has("hekate"),
          set: {
            state: "behind",
            proof: "versions",
            newest: "6.5.5",
            newest_nyx: "1.9.5",
            nyx: "1.7.0",
            oldest: "6.3.1",
            copies: 3,
            menu_checked: true,
            old: [
              { path: "bootloader/sys/nyx.bin", part: "menu", found: "1.7.0", newest: "1.9.5", how: "version" },
              { path: "hekate_ctcaer_6.3.1.bin", part: "extra_copy", found: "6.3.1", newest: "6.5.5", how: "version" },
            ],
          },
        };
  const systemLeftAlone = leftAlone.has("system_software");
  // A firmware update into the card's emuMMC shows as the installed version afterwards; one put in the firmware folder does not.
  const installedFirmware = emummc && placedFirmware && !blank ? placedFirmware : deep && emummc && !blank ? (current ? "23.5.0" : "23.0.1") : null;
  const code = blank ? "no_installed_version" : installedFirmware ? (current || installedFirmware === "23.5.0" ? "up_to_date" : "update_ready") : "no_installed_version";
  const appsBehind = apps.filter((a) => a.status === "behind" && !a.left_alone).length;
  const behind = appsBehind + (ams.status === "behind" && !ams.left_alone ? 1 : 0) + (hekate.status === "behind" && !hekate.left_alone ? 1 : 0) + (code === "update_ready" && !systemLeftAlone ? 1 : 0);
  return {
    card: care,
    start_up: { atmosphere: ams, hekate },
    firmware: {
      installed: installedFirmware,
      installed_note: installedFirmware ? null : emummc ? "not_asked" : "no_emummc",
      folder: placedFirmware && !emummc ? { present: true, nca_files: MOCK_FIRMWARE.files, other_files: 0, bytes: MOCK_FIRMWARE.bytes } : { present: false, nca_files: 0, other_files: 0, bytes: 0 },
      folder_version: null,
      left_alone: systemLeftAlone,
      verdict: {
        code,
        message: "The newest firmware Atmosphere and Hekate support is 23.5.0.",
        stay_on: null,
        official_latest: "23.5.0",
        have: installedFirmware,
        wanted: "23.5.0",
        supported_max: "23.5.0",
        supported_now: current ? "23.5.0" : "23.0.1",
        limited_by: null,
        recommended: "23.5.0",
        start_up_update_first: !current && !blank,
        folder_missing: true,
      },
    },
    record: {
      state: (placedFirmware && !emummc) || leftAlone.size > 0 ? "ok" : "none",
      items: [
        ...(placedFirmware && !emummc ? [{ id: "system_software", version: placedFirmware, installed_at: now, files: MOCK_FIRMWARE.files, left_alone: systemLeftAlone }] : systemLeftAlone ? [{ id: "system_software", version: null, installed_at: null, files: 0, left_alone: true }] : []),
        ...[...leftAlone].filter((id) => id !== "system_software").map((id) => ({ id, version: null, installed_at: null, files: 0, left_alone: true })),
      ],
    },
    contents: nothing ? null : { themes: current || blank ? [] : [{ title_id: "0100000000001000" }, { title_id: "0100000000001007" }], themes_switched_off: 0, theme_guard: false },
    apps: { state: nothing ? "not_read" : "ok", catalogue: { available: true, from: "appstore", packages: 518 }, truncated: false, counts: { ...counts(apps), behind: appsBehind, left_alone: apps.filter((a) => a.left_alone && a.status === "behind").length }, items: apps },
    issues: [],
    summary: {
      out_of_date: 0,
      missing: 0,
      unknown: 0,
      attention: 0,
      problems: 0,
      apps_behind: appsBehind,
      apps_not_installed: apps.filter((a) => a.status === "not_installed").length,
      plan_hint: blank ? "set_up" : nothing ? "look_only" : behind > 0 ? "make_current" : "nothing",
    },
  };
}

export function mockOnline(kind: CareOnline, refresh: boolean): OnlineState {
  return online(kind, refresh);
}

/** What the engine reports while it looks: the card's own files first, then the online lookups one by one. */
export function careBeats(card: CardInfo, refresh: boolean): JobProgress[] {
  const events: JobProgress[] = [];
  events.push({ stage: "cards", message: t("care.loading.startup"), found: { cards: 0, apps: 0 } });
  for (let n = 4; n <= 15; n += 3) events.push({ stage: "cards", message: t("care.loading.apps"), found: { cards: 0, apps: n } });
  const lookups: Array<[string, string]> = [
    ["official", "Newest firmware"],
    ["catalogue", "App catalogue"],
    ["atmosphere", "Atmosphere"],
    ["hekate", "Hekate"],
    ["firmware", "Firmware sources"],
    ["app:sphaira", "sphaira"],
    ["app:sys-patch", "sys-patch"],
    ["app:lockpick", "Lockpick RCM"],
  ];
  lookups.forEach(([what, label], i) => events.push({ stage: "online", message: refresh ? t("care.loading.checking") : t("care.loading.lastAnswers"), done: i + 1, total: lookups.length, found: { checked: i + 1 }, discovered: [{ id: what, label, kind: "homebrew" }] }));
  events.push({ stage: "card", message: t("care.loading.comparing", { name: card.label }) });
  return events;
}

const HUES = [210, 160, 28, 330, 262, 190, 95, 12];

/** A small abstract picture standing in for an app's own icon (real ones are read from the app files). */
export function mockIcon(request: IconRequest): IconView {
  const key = request.kind === "nro" ? `nro-${request.path ?? ""}` : request.kind === "boot" ? `boot-${request.path ?? ""}` : `catalog-${request.name ?? ""}`;
  if (request.kind === "catalog" && request.network !== true) return { kind: request.kind, key, found: false, data_url: null, source: "catalog", reason: "not_downloaded" };
  let hash = 0;
  for (const c of key) hash = (hash * 31 + c.charCodeAt(0)) >>> 0;
  const hue = HUES[hash % HUES.length];
  const shape = hash % 3;
  const body = shape === 0 ? `<circle cx="32" cy="32" r="16" fill="hsl(${hue} 30% 95%)"/>` : shape === 1 ? `<rect x="16" y="16" width="32" height="32" rx="8" fill="hsl(${hue} 30% 95%)"/>` : `<path d="M32 14 50 48H14Z" fill="hsl(${hue} 30% 95%)"/>`;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="12" fill="hsl(${hue} 30% 42%)"/>${body}</svg>`;
  return { kind: request.kind, key, found: true, data_url: `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`, source: request.kind === "catalog" ? "catalog" : "card", reason: null };
}
