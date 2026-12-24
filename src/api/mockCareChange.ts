// ./src/api/mockCareChange.ts
/**
 * Made-up answers for "make this card current" on the mock engine (`?mock=1`, tests): a plan in the engine's own JSON shape (steps with sizes and
 * origins, the Home Menu themes switched off first, the space check), the staged progress of the work, and the result with the card re-read.
 * Names are the public apps' own names; sizes are invented.
 */
import type { CardStatus, CareApp, CareApplyView, CareFirmwarePlan, CarePlan, CarePlanChange, CarePlanChoice, CarePlanMove, CarePlanNote, CarePlanRequest, CarePlanStep, CareUndoView, CareVerifiedItem } from "./careTypes";
import { MOCK_FIRMWARE, mockOnline } from "./mockCare";
import type { JobProgress } from "./types";

const MB = 1_000_000;
const SIZES: Record<string, number> = { atmosphere: 38 * MB, hekate: 4 * MB, sys_patch: 190_000, ultrahand_overlay: 1_200_000, system_software: 340_474_472 };

/** The plain steps to finish on the console, as the engine words them (the app shows its own words from `en.json`). */
const DAYBREAK = [
  "Put the card in the console and start Atmosphere (through Hekate).",
  "Open the homebrew menu and start Daybreak.",
  "Choose Install and pick the firmware folder on the card.",
  "Turn on Preserve settings so your saves and settings are kept.",
  "Choose Install (FAT32 + exFAT) when the card is formatted FAT32 or exFAT.",
  "Let it finish and restart. Do not turn the console off while it installs.",
];

function sizeOf(id: string): number {
  return SIZES[id] ?? 900_000;
}

export function hashOf(text: string): string {
  let h = 0x811c9dc5;
  for (const c of text) h = Math.imul(h ^ c.charCodeAt(0), 0x01000193) >>> 0;
  return `${h.toString(16).padStart(8, "0")}${Math.imul(h, 2654435761).toString(16).padStart(8, "0")}`.slice(0, 16);
}

/** The made-up net file list of an app's update: its program file replaced, a new language file added. */
function mockChanges(id: string, present: boolean): CarePlanChange[] {
  const program: CarePlanChange = { path: `switch/${id}/${id}.nro`, action: present ? "replace" : "create" };
  return present ? [program, { path: `switch/${id}/lang/en.json`, action: "create" }] : [program];
}

/** The apps the mock card keeps loose in `switch/` whose newest package keeps each in a folder of its own (the owner's SWITCH2): proven by the name inside the file. */
const MOVING_APPS = new Set(["checkpoint", "moonlight_switch", "themezer_nx", "switch_theme_injector"]);
/** One that cannot be proven (another program under the same kind of name): left out and shown once. */
const STUCK_APPS = new Set(["ftpd_classic"]);
/** One whose build differs from the newest package and cannot be proven older: kept, and offered as the person's own choice (`replace`); the file dates are a clue only. */
const DIFFERENT_BUILD_APPS = new Set(["jksv"]);
const MOCK_FILE_DATE = "1 January 2023";
const MOCK_NEWEST_DATE = "1 May 2024";
const NEW_FOLDERS: Record<string, string> = { "Checkpoint.nro": "Checkpoint", "Moonlight-Switch.nro": "Moonlight-Switch", "themezer-nx.nro": "ThemezerNX", "NXThemesInstaller.nro": "Switch_themes_Installer" };

function mockMove(id: string, name: string, file: string, from: string | null, to: string): CarePlanMove {
  const folder = `switch/${NEW_FOLDERS[file] ?? file.replace(/\.nro$/i, "")}/`;
  return { item: id, name, from: `switch/${file}`, to: `${folder}${file}`, folder, proof: "nacp", why: `The name inside the old file (${name}) is the name inside the new one.`, text: `${name} ${from ?? "(unknown)"} -> ${to}: moves to ${folder} and removes switch/${file}` };
}

/** The made-up files an app's removal takes off (its program, and for a module or an overlay what the console starts it from), and the settings and saves that stay. */
function mockRemovalStep(app: CareApp, status: CardStatus): CarePlanStep {
  const program = app.installed?.path ?? `switch/${app.id}/${app.id}.nro`;
  const files: string[] = app.kind === "module" ? [`atmosphere/contents/0100000000000${(app.id.length * 37) % 900 + 100}/exefs.nsp`, `atmosphere/contents/0100000000000${(app.id.length * 37) % 900 + 100}/flags/boot2.flag`] : app.kind === "overlay" ? [program] : [program, `switch/${app.id}/icon.jpg`];
  const kept = app.kind === "module" ? [`config/${app.id}/config.ini`] : [`switch/${app.id}/settings.ini`, `switch/${app.id}/saves/slot1.sav`];
  const others = status.apps.items.filter((a) => a.kind === "overlay" && a.installed && a.id !== app.id).map((a) => a.name);
  const why = app.id === "ultrahand_overlay" && others.length > 0 ? `${others.join(", ")} ${others.length === 1 ? "is" : "are"} opened from it.` : null;
  return { order: 0, id: app.id, name: app.name, kind: "app", action: "remove", from: app.installed?.version ?? null, to: null, bytes: null, origin: null, proof: null, asset: null, note: null, themes: [], recorded_files: 0, changes: files.map((path) => ({ path, action: "remove" as const })), changes_total: files.length, moves: [], required_by: [], why, kept, kept_total: kept.length };
}

/** The steps of a plan that take an app off the card. */
export function mockRemovals(plan: CarePlan): CarePlanStep[] {
  return plan.steps.filter((s) => s.action === "remove");
}

/** A plan that only takes apps off the card. */
export function mockIsRemoval(plan: CarePlan): boolean {
  return plan.steps.length > 0 && plan.steps.every((s) => s.action === "remove");
}

function themesOf(status: CardStatus, on: boolean) {
  return on ? (status.contents?.themes ?? []).map((t) => ({ title_id: t.title_id, name: null })) : [];
}

/** True when the version `a` is lower than `b` (`23.0.1` before `23.5.0`). */
function versionBefore(a: string, b: string): boolean {
  const x = a.split(".").map(Number);
  const y = b.split(".").map(Number);
  for (let i = 0; i < 3; i += 1) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) < (y[i] ?? 0);
  }
  return false;
}

function startUpStep(id: string, name: string, item: { installed: string | null; latest: string | null }): CarePlanStep {
  return { order: 0, id, name, kind: "startup", action: item.installed ? "update" : "install", from: item.installed, to: item.latest, bytes: sizeOf(id), origin: { kind: "builtin", repo: id === "atmosphere" ? "Atmosphere-NX/Atmosphere" : "CTCaer/hekate", name: null, host: "github.com" }, proof: "sha256", asset: `${id}.zip`, note: null, themes: [], recorded_files: item.installed ? 120 : 0, changes: [], changes_total: 0, moves: [], required_by: [], why: null };
}

/**
 * What a plan for this card would be, from the card's own made-up status. It follows the real engine's selection rules (`carecurrent.rs`): `items` ticks
 * exactly those things; a thing that is left alone (the card's record, or `leave_alone` for this plan) is never planned; the Home Menu themes follow Atmosphere;
 * on the emuMMC route the firmware pulls in the start-up files that are too old for it, or is refused when they are left alone.
 */
export function mockCarePlan(status: CardStatus, request: CarePlanRequest, now: string, placedFirmware: string | null = null, folderFiles = 0, keysFound = true): CarePlan {
  // Like the engine: `remove` with no `items` plans only the removals.
  const chosen = request.items?.map((i) => i.toLowerCase()) ?? ((request.remove ?? []).length > 0 ? [] : undefined);
  const wants = (id: string) => (chosen ? chosen.includes(id) : true);
  const steps: CarePlanStep[] = [];
  const choices: CarePlanChoice[] = [];
  const savedLeft = new Set<string>([...(status.start_up.atmosphere.left_alone ? ["atmosphere"] : []), ...(status.start_up.hekate.left_alone ? ["hekate"] : []), ...status.apps.items.filter((a) => a.left_alone).map((a) => a.id), ...(status.firmware.left_alone ? ["system_software"] : [])]);
  const thisTime = new Set((request.leave_alone ?? []).map((i) => i.toLowerCase()));
  const replacing = new Set((request.replace ?? []).map((i) => i.toLowerCase()));
  const isLeft = (id: string) => savedLeft.has(id) || thisTime.has(id);
  const addChoice = (c: Pick<CarePlanChoice, "id" | "name" | "kind" | "from" | "to">, selected: boolean, unordered = false) => choices.push({ ...c, selected: selected && !isLeft(c.id), left_alone: isLeft(c.id), left_alone_saved: savedLeft.has(c.id), locked: false, required_by: [], why: null, unordered, applicable: true, skipped: null });
  const leftOut: CarePlanNote[] = [];
  const warnings: CarePlanNote[] = [];
  const refusals: CarePlanNote[] = [];
  // Like the engine: a blank card is set up, so everything missing is planned unless the person unticks it; on a Switch card missing things are planned only when asked for.
  const setUp = status.card.kind === "blank";
  const includeMissing = request.include_missing_startup === true || setUp;
  const includeRecommended = request.include_recommended === true || setUp;
  const startUp = [
    { id: "atmosphere", name: "Atmosphere", item: status.start_up.atmosphere, to: status.start_up.atmosphere.latest },
    { id: "hekate", name: "Hekate", item: status.start_up.hekate, to: status.start_up.hekate.latest },
  ];
  for (const s of startUp) {
    const needs = s.item.status === "behind" || (s.item.status === "not_on_card" && (chosen !== undefined || includeMissing));
    if (s.item.status === "behind" || (s.item.status === "not_on_card" && includeMissing) || (wants(s.id) && needs)) addChoice({ id: s.id, name: s.name, kind: "startup", from: s.item.installed, to: s.to }, wants(s.id) && needs);
    if (!wants(s.id) || !needs || isLeft(s.id)) continue;
    steps.push(startUpStep(s.id, s.name, { installed: s.item.installed, latest: s.to }));
  }
  for (const app of status.apps.items) {
    // An order that cannot be proven is the person's own choice: listed, never ticked by "update everything", ticked when asked for by name (like the engine).
    const unordered = app.status === "different" || app.status === "version_unknown";
    const wantedNew = app.status === "not_installed" && ((chosen !== undefined && wants(app.id)) || (includeRecommended && app.recommended));
    // An app whose build differs and whose age cannot be proven is kept, unless the person chose to replace it (the file is saved first, Undo puts it back).
    const flat = app.installed?.path?.match(/^switch\/([^/]+\.nro)$/i) ?? null;
    const differentBuild = app.status === "different" && DIFFERENT_BUILD_APPS.has(app.id) && flat !== null;
    const replaced = differentBuild && replacing.has(app.id);
    const kept = differentBuild && !replaced;
    const needs = app.status === "behind" || wantedNew || (unordered && chosen !== undefined && wants(app.id)) || (replaced && wants(app.id));
    // The engine's layout rules: an app kept loose in `switch/` whose newest package keeps it in a folder of its own MOVES when the old file is provably the same app; when it
    // cannot be proven, it is left out and shown once as "not updated" (the choice is not offered as a tick).
    const moving = flat !== null && app.status === "behind" && MOVING_APPS.has(app.id);
    const stuck = flat !== null && app.status === "behind" && STUCK_APPS.has(app.id);
    if (app.latest && (app.status === "behind" || unordered || (app.status === "not_installed" && includeRecommended && app.recommended) || (wants(app.id) && needs))) {
      addChoice({ id: app.id, name: app.name, kind: "app", from: app.installed?.version ?? null, to: app.latest.version }, wants(app.id) && needs && !stuck && !kept, unordered && !replaced);
      if (kept && wants(app.id) && !isLeft(app.id)) {
        const file = app.installed?.path ?? "";
        const skipped: CarePlanNote = { code: "different_build", item: app.id, name: app.name, what_happened: `Your card has a different build of ${app.name} (${file}) than the newest package, and nothing proves yours is older, so it is kept.`, still_safe: "Nothing was changed, and your copy of the app still works as it did.", what_to_do: "Leave it as it is, or choose Use the newest build: your file is saved first and Undo puts it back.", replace_id: app.id, clue: `The file on your card is dated ${MOCK_FILE_DATE}; the newest build is dated ${MOCK_NEWEST_DATE}.` };
        Object.assign(choices[choices.length - 1], { applicable: false, selected: false, skipped });
        leftOut.push(skipped);
      }
      if (stuck && wants(app.id) && !isLeft(app.id)) {
        const skipped: CarePlanNote = { code: "files_elsewhere", item: app.id, name: app.name, what_happened: `${app.name} is on the card, but the newest version keeps its files somewhere else, and this app could not prove the old file is the same app (the name inside ${flat?.[1]} is not the name inside the newest file).`, still_safe: "Nothing was changed, and your copy of the app still works as it did.", what_to_do: "Leave it as it is, or remove it by hand and install the newest version." };
        Object.assign(choices[choices.length - 1], { applicable: false, selected: false, skipped });
        leftOut.push(skipped);
      }
    }
    if (!wants(app.id) || !needs || !app.latest || isLeft(app.id) || stuck || kept) continue;
    const store = app.latest.from === "appstore";
    const move: CarePlanMove | null = moving && flat ? mockMove(app.id, app.name, flat[1], app.installed?.version ?? null, app.latest.version) : null;
    const changes: CarePlanChange[] = move ? [{ path: move.to, action: "create" }] : mockChanges(app.id, !!app.installed);
    steps.push({ order: 0, id: app.id, name: app.name, kind: "app", action: app.installed ? "update" : "install", from: app.installed?.version ?? null, to: app.latest.version, bytes: sizeOf(app.id), origin: { kind: store ? "appstore" : "builtin", repo: store ? "https://switch.cdn.fortheusers.org" : "owner/repo", name: store ? app.name : null, host: store ? "switch.cdn.fortheusers.org" : "github.com" }, proof: store ? "md5" : "sha256", asset: `${app.name}.zip`, note: null, themes: [], recorded_files: app.tracked_by === "record" ? 4 : 0, changes, changes_total: changes.length, moves: move ? [move] : [], required_by: [], why: null });
  }
  // ---- Removal: apps taken OFF the card (`remove`). The plan names each file that goes and the settings and saves that stay; a removal that would leave another app without what it needs is a warning with the step's `why`. ----
  for (const id of (request.remove ?? []).filter((x) => !chosen?.includes(x.toLowerCase()))) {
    if (id === "atmosphere" || id === "hekate" || id === "system_software") {
      refusals.push({ code: "remove_not_allowed", item: id, name: id === "atmosphere" ? "Atmosphere" : id === "hekate" ? "Hekate" : "Firmware", what_happened: "The start-up files and the firmware are not taken off the card from here.", still_safe: "Nothing was changed.", what_to_do: "Leave them on the card. Update them from Homebrew or Firmware." });
      continue;
    }
    const app = status.apps.items.find((a) => a.id === id);
    if (!app || !app.installed) {
      leftOut.push({ code: app ? "remove_not_installed" : "remove_unknown", item: id, name: app?.name ?? id, what_happened: `${app?.name ?? id} is not on this card, so there is nothing to remove.`, still_safe: "Nothing was changed.", what_to_do: "Nothing to do." });
      continue;
    }
    steps.push(mockRemovalStep(app, status));
    const needed = app.id === "ultrahand_overlay" && status.apps.items.some((a) => a.kind === "overlay" && a.installed && a.id !== app.id) ? status.apps.items.filter((a) => a.kind === "overlay" && a.installed && a.id !== app.id).map((a) => a.name) : [];
    if (needed.length > 0) {
      warnings.push({ code: "remove_breaks_dependants", item: app.id, name: app.name, what_happened: `${needed.join(", ")} ${needed.length === 1 ? "is" : "are"} opened from ${app.name}, so ${needed.length === 1 ? "it" : "they"} will not open without it.`, still_safe: `${needed.join(", ")} ${needed.length === 1 ? "stays" : "stay"} on the card, and Undo puts ${app.name} back.`, what_to_do: `Keep ${app.name}, or remove ${needed.length === 1 ? "that app" : "those apps"} too.` });
    }
  }
  const byName = chosen?.includes("system_software") === true;
  const version = status.firmware.verdict.recommended;
  // The route is found from the card: an emuMMC partition takes the offline emuMMC route, anything else the firmware folder.
  const toEmummc = request.system_route !== "folder" && status.card.facts?.emummc?.kind === "partition" && status.card.facts.emummc.enabled !== false;
  // The firmware is planned when it is asked for by name (a download of hundreds of megabytes), and, on a card with an emuMMC, inside "make this
  // card current" when it is behind: nothing is left for the person to do on the console.
  const asked = (byName || (chosen === undefined && toEmummc && status.firmware.verdict.code === "update_ready")) && !isLeft("system_software");
  // The firmware is a choice too: on a card with an emuMMC when the key file is found and it is behind, or whenever it was named.
  if (status.firmware.verdict.code === "update_ready" && version && ((toEmummc && keysFound) || byName)) addChoice({ id: "system_software", name: "Firmware", kind: "system", from: status.firmware.installed, to: version }, byName || (chosen === undefined && toEmummc));
  let firmware: CareFirmwarePlan | null = null;
  if (chosen === undefined && toEmummc && !keysFound) {
    leftOut.push({ code: "keys_missing", item: "system_software", name: "Firmware", what_happened: "This card has an emuMMC, but the app needs your console's key file (prod.keys) to read its firmware, and it could not find it, so the firmware was not checked or updated.", still_safe: "Nothing was changed, and the rest of this update goes ahead. The key file is never shown, copied or sent anywhere.", what_to_do: "Put your prod.keys in the keys folder next to the app (or in the switch folder on the card, or in ~/.switch). The app finds it by itself; then plan again." });
  }
  if (asked && version && toEmummc && !keysFound && placedFirmware !== version) {
    // The key file is looked for before anything is downloaded: said now, in three parts, and never shown.
    const note: CarePlanNote = { code: "keys_missing", item: "system_software", name: "Firmware", what_happened: `To put firmware ${version} into this card's emuMMC offline, the app needs your console's key file (prod.keys), and it could not find it.`, still_safe: "Nothing was changed, and nothing was downloaded. The key file is never shown, copied or sent anywhere.", what_to_do: "Put your prod.keys in the keys folder next to the app (or in the switch folder on the card, or in ~/.switch). The app finds it by itself; then plan again." };
    (byName ? refusals : leftOut).push(note);
  } else if (asked && version && toEmummc && placedFirmware === version) {
    leftOut.push({ code: "already_current", item: "system_software", name: "Firmware", what_happened: `Firmware ${version} is already installed on this card's emuMMC.`, still_safe: "Nothing was changed.", what_to_do: "Nothing to do." });
  } else if (asked && version && toEmummc) {
    const bytes = sizeOf("system_software");
    steps.push({ order: 0, id: "system_software", name: "Firmware", kind: "system", action: "emummc_update", from: status.firmware.installed, to: version, bytes, origin: { kind: "github", repo: "THZoria/NX_Firmware", name: `Firmware.${version}.zip`, host: "github.com" }, proof: "sha256", asset: `Firmware.${version}.zip`, note: null, themes: [], recorded_files: 0, changes: [], changes_total: 0, moves: [], required_by: [], why: null });
    firmware = { route: "emummc", version, asset: `Firmware.${version}.zip`, bytes, host: "github.com", repo: "THZoria/NX_Firmware", folder: "emuMMC", replaces_files: 0, empties_folder: false, left_alone: 0, checks: ["checksum", "archive", "contents", "space"], console_changes: false, daybreak: [] };
    // THE DEPENDENCY RULE: into the emuMMC the start-up files that are too old for this firmware go in first, in the same plan, and the plan says so.
    const ams = status.start_up.atmosphere;
    if (status.firmware.verdict.start_up_update_first && ams.status === "behind" && ams.supports_up_to !== null && versionBefore(ams.supports_up_to, version)) {
      if (isLeft("atmosphere")) {
        refusals.push({ code: "update_startup_first", item: "system_software", name: "Firmware", what_happened: `The Atmosphere and Hekate on this card do not support firmware ${version} yet.`, still_safe: "Nothing was changed: the emuMMC stays on its old firmware.", what_to_do: "Include Atmosphere and Hekate in this update (they go in first), then the firmware." });
      } else {
        const existing = steps.find((s) => s.id === "atmosphere");
        const atmosphere = existing ?? startUpStep("atmosphere", "Atmosphere", { installed: ams.installed, latest: ams.latest });
        atmosphere.required_by = ["system_software"];
        atmosphere.why = "It goes in first because the firmware in this update needs a newer Atmosphere than the one on the card.";
        if (!existing) {
          steps.push(atmosphere);
          warnings.push({ code: "startup_first", item: "atmosphere", name: "Atmosphere", what_happened: `Atmosphere goes in first, because the Atmosphere on this card is too old to start firmware ${version} and the firmware step needs it.`, still_safe: "Nothing was changed. If the firmware step stops, the card still starts on the old firmware with the new start-up files.", what_to_do: "Nothing to do. To keep this version of Atmosphere, leave the firmware out of this update too." });
        }
        const pulled = choices.find((c) => c.id === "atmosphere");
        if (pulled) Object.assign(pulled, { selected: true, locked: true, required_by: ["system_software"], why: atmosphere.why });
      }
    }
    warnings.push({ code: "emummc_update_order", item: "system_software", name: "Firmware", what_happened: `Firmware ${version} is installed into this card's emuMMC after everything else in this update. If it stops, the card still starts on the old firmware with the new start-up files.`, still_safe: "The emuMMC's original bytes are saved before anything is written, and applying that undo file puts the emuMMC back exactly. The console's own system storage is never touched.", what_to_do: "Nothing to do. Keep your own backup image of the emuMMC as well." });
  } else if (asked && version && placedFirmware === version) {
    leftOut.push({ code: "already_placed", item: "system_software", name: "Firmware", what_happened: `Firmware ${version} is already in the card's firmware folder, file for file.`, still_safe: "Nothing was changed.", what_to_do: "Nothing to do: open Daybreak on your console to install it." });
  } else if (asked && version && folderFiles > 0 && request.replace_firmware_folder !== true) {
    leftOut.push({ code: "firmware_folder_not_empty", item: "system_software", name: "Firmware", what_happened: `The card's firmware folder is not empty: it holds ${folderFiles} files, and putting firmware ${version} there means emptying it first.`, still_safe: "Nothing was changed, and nothing in that folder was touched.", what_to_do: "Approve emptying the folder to go on: every file in it is saved first and Undo puts each one back exactly." });
  } else if (asked && version) {
    const bytes = sizeOf("system_software");
    steps.push({ order: 0, id: "system_software", name: "Firmware", kind: "system", action: "place", from: status.firmware.installed, to: version, bytes, origin: { kind: "github", repo: "THZoria/NX_Firmware", name: `Firmware.${version}.zip`, host: "github.com" }, proof: "sha256", asset: `Firmware.${version}.zip`, note: null, themes: [], recorded_files: 0, changes: [], changes_total: 0, moves: [], required_by: [], why: null });
    firmware = { route: "folder", version, asset: `Firmware.${version}.zip`, bytes, host: "github.com", repo: "THZoria/NX_Firmware", folder: "firmware", replaces_files: folderFiles, empties_folder: folderFiles > 0, left_alone: 0, checks: ["checksum", "archive", "contents", "space"], console_changes: false, daybreak: DAYBREAK };
    if (status.firmware.verdict.start_up_update_first && !steps.some((s) => s.kind === "startup")) {
      warnings.push({ code: "update_startup_first", item: "system_software", name: "Firmware", what_happened: `The Atmosphere and Hekate on this card do not support firmware ${version} yet.`, still_safe: "Putting the files on the card changes nothing on the console.", what_to_do: "Update Atmosphere and Hekate before you run Daybreak, or the card may not start Atmosphere afterwards." });
    }
  } else if (status.firmware.verdict.code === "update_ready" && !isLeft("system_software") && chosen === undefined) {
    steps.push({ order: 0, id: "system_software", name: "Firmware", kind: "system", action: "none", from: status.firmware.installed, to: status.firmware.verdict.wanted, bytes: null, origin: null, proof: null, asset: null, note: "The console's firmware is updated separately (with Daybreak); this app does not download it in this version.", themes: [], recorded_files: 0, changes: [], changes_total: 0, moves: [], required_by: [], why: null });
  }
  // The Home Menu themes follow Atmosphere (or the firmware when only that changes): never a choice of their own.
  const atmosphereChanges = steps.some((s) => s.id === "atmosphere" && s.action === "update");
  const systemChanges = steps.some((s) => s.kind === "system" && s.action !== "none");
  const forced = request.switch_off_themes === true && !atmosphereChanges && !systemChanges;
  const themes = themesOf(status, (request.switch_off_themes ?? (atmosphereChanges || systemChanges)) && (steps.some((s) => s.action !== "none") || systemChanges));
  if (themes.length > 0) {
    steps.push({ order: 0, id: "themes", name: "Home Menu themes", kind: "cleanup", action: "quarantine", from: null, to: null, bytes: null, origin: null, proof: null, asset: null, note: null, themes, recorded_files: 0, changes: [], changes_total: 0, moves: [], required_by: forced ? [] : [atmosphereChanges ? "atmosphere" : "system_software"], why: forced ? "You asked for the themes to be switched off." : `It is not a choice of its own: the themes are switched off first whenever ${atmosphereChanges ? "Atmosphere is updated" : "the firmware changes"}, and kept on the card.` });
  } else if (chosen !== undefined && chosen.length > 0 && !atmosphereChanges && !systemChanges && status.start_up.atmosphere.status === "behind" && !wants("atmosphere") && (status.contents?.themes.length ?? 0) > 0 && request.switch_off_themes !== true) {
    warnings.push({ code: "themes_stay_on", item: "themes", name: null, what_happened: "Your Home Menu themes stay on, because Atmosphere is not part of this update. They are switched off first only when Atmosphere or the firmware changes.", still_safe: "Nothing was changed.", what_to_do: "Tick Atmosphere again if you want it updated: its themes are then switched off first and kept on the card." });
  }
  // The firmware that goes into the emuMMC is applied last, after every file of the card (the engine orders the list the same way).
  const rank = (s: CarePlanStep) => (s.kind === "cleanup" ? 0 : s.kind === "startup" ? 1 : s.kind === "system" && s.action === "emummc_update" ? 4 : s.kind === "system" ? 2 : 3);
  steps.sort((a, b) => rank(a) - rank(b));
  steps.forEach((s, i) => (s.order = i + 1));
  const changes = steps.filter((s) => s.action === "update" || s.action === "install" || s.action === "place" || s.action === "emummc_update");
  const bytes = changes.reduce((sum, s) => sum + (s.bytes ?? 0), 0);
  const free = status.card.free_bytes;
  const removals = steps.filter((s) => s.action === "remove");
  const removalOnly = steps.length > 0 && removals.length === steps.length;
  const needed = removalOnly ? 0 : bytes + 4 * 1024 * 1024;
  const fits = free === null || free >= needed;
  const appChanges = changes.filter((s) => s.kind !== "system");
  const updates = appChanges.filter((s) => s.action === "update").length;
  const adds = appChanges.length - updates;
  const moves = steps.flatMap((s) => s.moves);
  return {
    plan_hash: hashOf(`${status.card.label}|${steps.map((s) => `${s.id}:${s.from}>${s.to}`).join(",")}|${themes.length}`),
    card: `card:${status.card.label}`,
    executable: refusals.length === 0 && (changes.length > 0 || themes.length > 0 || removals.length > 0),
    sentence: { updates, adds, removes: removals.length, moves: moves.length, bytes, themes_switched_off: themes.length, system: firmware?.version ?? null, themes_because: atmosphereChanges ? "atmosphere" : "system_software", text: "" },
    steps,
    choices,
    moves,
    downloads: changes.map((s) => ({ item: s.id, name: s.asset ?? s.id, host: s.origin?.host ?? "", bytes: s.bytes, proof: s.proof ?? "none" })),
    themes,
    space: { needed_bytes: needed, free_bytes: free, over_by_bytes: free === null ? 0 : Math.max(0, needed - free), fits, estimate: !removalOnly },
    left_out: leftOut,
    kept: { left_alone: choices.filter((c) => c.left_alone).length, current: status.apps.counts.current },
    refusals: fits ? refusals : [...refusals, { code: "no_space", item: "card", name: null, what_happened: "The card does not have room for the downloads.", still_safe: "Nothing was changed.", what_to_do: "Make room on the card, then plan again." }],
    warnings,
    firmware,
    games: { separate: true, note: "Game updates and extra content are handled by your game library and the waiting list, not by this plan." },
    undo: { kept_on: "this computer", until: "the console uses the card" },
    card_identity: { label: status.card.label ?? "", size_bytes: status.card.size_bytes, model: null },
    online: mockOnline("ok", request.refresh === true),
    looked_at: now,
  };
}


/**
 * The staged progress of getting the files and putting them on the card, with the engine's own kinds of counts and stage names. A plan with the
 * emuMMC route has a fourth group after the card's files: the firmware going into the emuMMC (written, then read back), and its get group
 * has the two read-only emuMMC steps (reading the emuMMC, preparing the change) after the download and the checks.
 */
export function mockCareWorkBeats(plan: CarePlan, labels: { get: string; write: string; checked: string }): JobProgress[][] {
  const items = plan.steps.filter((s) => s.kind === "startup" || s.kind === "app");
  const placed = plan.steps.find((s) => s.kind === "system" && s.action === "place");
  const emummc = plan.steps.find((s) => s.kind === "system" && s.action === "emummc_update");
  const system = placed ?? emummc;
  const get: JobProgress[] = items.map((s, i) => ({ stage: "download", message: `Downloading ${s.name}`, done: i, total: items.length, found: { items: i, files: i * 40 }, discovered: i > 0 ? [{ id: items[i - 1].id, label: items[i - 1].name, kind: "homebrew", result: "current" as const }] : undefined }));
  if (system) {
    // A big download: the engine's own bytes (found.bytes / found.bytes_total) while it downloads and then while it checks every file.
    const total = system.bytes ?? 340_474_472;
    for (const f of [0, 0.2, 0.55, 0.9, 1]) get.push({ stage: "download", message: "Downloading Firmware", found: { bytes: Math.round(total * f), bytes_total: total } });
    for (const f of [0.3, 0.7, 1]) get.push({ stage: "prove", message: "Checking Firmware", found: { bytes: Math.round(MOCK_FIRMWARE.bytes * f), bytes_total: MOCK_FIRMWARE.bytes } });
  }
  if (emummc) {
    // Read-only: the engine reads the card's emuMMC and prepares the change on this computer, with no counts (it says so in words).
    get.push({ stage: "emummc_read", message: "Reading the card's emuMMC (read-only)" }, { stage: "emummc_prepare", message: "Preparing the emuMMC change on this computer (the card is only read)" });
  }
  const write: JobProgress[] = placed
    ? [
        { stage: "save", message: "Saving the old files first", found: { files: 0, files_total: MOCK_FIRMWARE.files } },
        { stage: "write", message: "Putting Firmware on the card", found: { files: 60, files_total: MOCK_FIRMWARE.files } },
        { stage: "write", message: "Putting Firmware on the card", found: { files: 180, files_total: MOCK_FIRMWARE.files } },
        { stage: "finish", message: "Finishing and writing the card's record", found: { files: MOCK_FIRMWARE.files, files_total: MOCK_FIRMWARE.files } },
      ]
    : [
        { stage: "save", message: "Saving the old files first", done: 0, total: 6, found: { files: 0, files_total: 6 } },
        { stage: "write", message: `Putting ${items[0]?.name ?? "the files"} on the card`, done: 3, total: 6, found: { files: 3, files_total: 6 } },
        { stage: "finish", message: "Finishing and writing the card's record", done: 6, total: 6, found: { files: 6, files_total: 6 } },
      ];
  const groups = [get, write];
  if (emummc) groups.push([{ stage: "emummc_write", message: "Writing the firmware into the emuMMC (every changed area is saved first)" }, { stage: "emummc_verify", message: "Reading the emuMMC back to check it" }]);
  groups.push([{ stage: "verify", message: labels.checked }]);
  return groups;
}

/** The card as the update left it (every item shows its new version). */
export function mockCareApplied(plan: CarePlan, run: string): CareApplyView {
  const items: CareVerifiedItem[] = plan.steps
    .filter((s) => s.kind === "startup" || s.kind === "app" || (s.kind === "system" && s.action === "place"))
    .map((s): CareVerifiedItem => (s.action === "remove" ? { id: s.id, name: s.name, expected: null, found: null, state: "removed" } : { id: s.id, name: s.name, expected: s.to, found: s.to, state: "current" }));
  // A removal writes nothing: the checked files are the ones that should be gone, and the count says how many were taken off.
  const removed = mockRemovals(plan).reduce((n, s) => n + s.changes_total, 0);
  const files = mockIsRemoval(plan) ? removed : items.filter((i) => i.id !== "system_software").length * 24 + 1 + (plan.firmware && plan.firmware.route !== "emummc" ? MOCK_FIRMWARE.files : 0);
  const verify = { run, state: "applied", card: plan.card, verify: { checked: files + plan.themes.length, ok: files + plan.themes.length, mismatches: [] }, items, now_current: true, summary: "Your card is now current: every file is as the update made it." };
  return { plan_hash: plan.plan_hash, card: plan.card, undo_id: run, run, resumed: false, files_written: mockIsRemoval(plan) ? 0 : files, files_removed: mockIsRemoval(plan) ? removed : items.length > 1 ? 3 : 0, themes_switched_off: plan.themes.length, bytes_written: plan.sentence.bytes, verify, emummc: plan.firmware?.route === "emummc" ? { target: plan.firmware.version, delta: "emummc-firmware.delta", undo_file: "undo-emummc-firmware.delta", undo_confirm: "0123456789abcdef", verified: { ok: true }, summary: `The emuMMC now runs firmware ${plan.firmware.version} (checked: every changed area, the version and the boot packages).` } : null, summary: verify.summary };
}

export function mockCareUndone(card: string, run: string, plan: CarePlan | undefined): CareUndoView {
  const items = plan?.steps.filter((s) => s.kind === "startup" || s.kind === "app").length ?? 0;
  return { run, card, state: "undone", files_restored: items * 8, files_removed: items * 16 + 1, themes_switched_on: plan?.themes.length ?? 0, system_software_put_back: plan?.firmware?.route === "emummc", summary: "Your card is back as it was." };
}
