// ./src/api/mockCareChange.ts
/**
 * Made-up answers for "make this card current" on the mock engine (`?mock=1`, tests): a plan in the engine's own JSON shape (steps with sizes and
 * origins, the Home Menu themes switched off first, the space check), the staged progress of the work, and the result with the card re-read.
 * Names are the public apps' own names; sizes are invented.
 */
import type { CardStatus, CareApplyView, CarePlan, CarePlanChange, CarePlanRequest, CarePlanStep, CareUndoView, CareVerifiedItem } from "./careTypes";
import { mockOnline } from "./mockCare";
import type { JobProgress } from "./types";

const MB = 1_000_000;
const SIZES: Record<string, number> = { atmosphere: 38 * MB, hekate: 4 * MB, sys_patch: 190_000, ultrahand_overlay: 1_200_000 };

function sizeOf(id: string): number {
  return SIZES[id] ?? 900_000;
}

function hashOf(text: string): string {
  let h = 0x811c9dc5;
  for (const c of text) h = Math.imul(h ^ c.charCodeAt(0), 0x01000193) >>> 0;
  return `${h.toString(16).padStart(8, "0")}${Math.imul(h, 2654435761).toString(16).padStart(8, "0")}`.slice(0, 16);
}

/** The made-up net file list of an app's update: its program file replaced, a new language file added. */
function mockChanges(id: string, present: boolean): CarePlanChange[] {
  const program: CarePlanChange = { path: `switch/${id}/${id}.nro`, action: present ? "replace" : "create" };
  return present ? [program, { path: `switch/${id}/lang/en.json`, action: "create" }] : [program];
}

/** What a plan for this card would be, from the card's own made-up status. */
export function mockCarePlan(status: CardStatus, request: CarePlanRequest, now: string): CarePlan {
  const chosen = request.items?.map((i) => i.toLowerCase());
  const wants = (id: string) => (chosen ? chosen.includes(id) : true);
  const steps: CarePlanStep[] = [];
  const startUp = [
    { id: "atmosphere", name: "Atmosphere", item: status.start_up.atmosphere, to: status.start_up.atmosphere.latest },
    { id: "hekate", name: "Hekate", item: status.start_up.hekate, to: status.start_up.hekate.latest },
  ];
  for (const s of startUp) {
    const needs = s.item.status === "behind" || (chosen !== undefined && s.item.status === "not_on_card");
    if (!wants(s.id) || !needs) continue;
    steps.push({ order: 0, id: s.id, name: s.name, kind: "startup", action: s.item.installed ? "update" : "install", from: s.item.installed, to: s.to, bytes: sizeOf(s.id), origin: { kind: "builtin", repo: s.id === "atmosphere" ? "Atmosphere-NX/Atmosphere" : "CTCaer/hekate", name: null, host: "github.com" }, proof: "sha256", asset: `${s.id}.zip`, note: null, themes: [], recorded_files: s.item.installed ? 120 : 0, changes: [], changes_total: 0 });
  }
  for (const app of status.apps.items) {
    const needs = app.status === "behind" || (chosen !== undefined && app.status === "not_installed");
    if (!wants(app.id) || !needs || !app.latest) continue;
    const store = app.latest.from === "appstore";
    steps.push({ order: 0, id: app.id, name: app.name, kind: "app", action: app.installed ? "update" : "install", from: app.installed?.version ?? null, to: app.latest.version, bytes: sizeOf(app.id), origin: { kind: store ? "appstore" : "builtin", repo: store ? "https://switch.cdn.fortheusers.org" : "owner/repo", name: store ? app.name : null, host: store ? "switch.cdn.fortheusers.org" : "github.com" }, proof: store ? "md5" : "sha256", asset: `${app.name}.zip`, note: null, themes: [], recorded_files: app.tracked_by === "record" ? 4 : 0, changes: mockChanges(app.id, !!app.installed), changes_total: mockChanges(app.id, !!app.installed).length });
  }
  const atmosphereChanges = steps.some((s) => s.id === "atmosphere" && s.action === "update");
  const themes = (request.switch_off_themes ?? atmosphereChanges) && steps.length > 0 ? (status.contents?.themes ?? []).map((t) => ({ title_id: t.title_id, name: null })) : [];
  if (status.firmware.verdict.code === "update_ready") {
    steps.push({ order: 0, id: "system_software", name: "System software", kind: "system", action: "none", from: status.firmware.installed, to: status.firmware.verdict.wanted, bytes: null, origin: null, proof: null, asset: null, note: "The console's system software is updated separately (with Daybreak); this app does not download it in this version.", themes: [], recorded_files: 0, changes: [], changes_total: 0 });
  }
  if (themes.length > 0) steps.push({ order: 0, id: "themes", name: "Home Menu themes", kind: "cleanup", action: "quarantine", from: null, to: null, bytes: null, origin: null, proof: null, asset: null, note: null, themes, recorded_files: 0, changes: [], changes_total: 0 });
  const rank = { cleanup: 0, startup: 1, system: 2, app: 3 } as const;
  steps.sort((a, b) => rank[a.kind] - rank[b.kind]);
  steps.forEach((s, i) => (s.order = i + 1));
  const changes = steps.filter((s) => s.action === "update" || s.action === "install");
  const bytes = changes.reduce((sum, s) => sum + (s.bytes ?? 0), 0);
  const free = status.card.free_bytes;
  const needed = bytes + 4 * 1024 * 1024;
  const fits = free === null || free >= needed;
  const updates = changes.filter((s) => s.action === "update").length;
  const adds = changes.length - updates;
  return {
    plan_hash: hashOf(`${status.card.label}|${steps.map((s) => `${s.id}:${s.from}>${s.to}`).join(",")}|${themes.length}`),
    card: `card:${status.card.label}`,
    executable: changes.length > 0 || themes.length > 0,
    sentence: { updates, adds, bytes, themes_switched_off: themes.length, text: "" },
    steps,
    downloads: changes.map((s) => ({ item: s.id, name: s.asset ?? s.id, host: s.origin?.host ?? "", bytes: s.bytes, proof: s.proof ?? "none" })),
    themes,
    space: { needed_bytes: needed, free_bytes: free, over_by_bytes: free === null ? 0 : Math.max(0, needed - free), fits, estimate: true },
    left_out: [],
    kept: { left_alone: 0, current: status.apps.counts.current },
    refusals: fits ? [] : [{ code: "no_space", item: "card", name: null, what_happened: "The card does not have room for the downloads.", still_safe: "Nothing was changed.", what_to_do: "Make room on the card, then plan again." }],
    warnings: [],
    games: { separate: true, note: "Game updates and extra content are handled by your game library and the waiting list, not by this plan." },
    undo: { kept_on: "this computer", until: "the console uses the card" },
    card_identity: { label: status.card.label ?? "", size_bytes: status.card.size_bytes, model: null },
    online: mockOnline("ok", request.refresh === true),
    looked_at: now,
  };
}

/** The staged progress of getting the files and putting them on the card, with the engine's own kinds of counts. */
export function mockCareWorkBeats(plan: CarePlan, labels: { get: string; write: string; checked: string }): JobProgress[][] {
  const items = plan.steps.filter((s) => s.kind === "startup" || s.kind === "app");
  const get: JobProgress[] = items.map((s, i) => ({ stage: "download", message: `Downloading ${s.name}`, done: i, total: items.length, found: { items: i, files: i * 40 }, discovered: i > 0 ? [{ id: items[i - 1].id, label: items[i - 1].name, kind: "homebrew", result: "current" as const }] : undefined }));
  const write: JobProgress[] = [
    { stage: "save", message: "Saving the old files first", done: 0, total: 6, found: { files: 0 } },
    { stage: "write", message: `Putting ${items[0]?.name ?? "the files"} on the card`, done: 3, total: 6, found: { files: 3 } },
    { stage: "finish", message: "Finishing and writing the card's record", done: 6, total: 6, found: { files: 6 } },
  ];
  return [get, write, [{ stage: "verify", message: labels.checked }]];
}

/** The card as the update left it (every item shows its new version). */
export function mockCareApplied(plan: CarePlan, run: string): CareApplyView {
  const items: CareVerifiedItem[] = plan.steps
    .filter((s) => s.kind === "startup" || s.kind === "app")
    .map((s) => ({ id: s.id, name: s.name, expected: s.to, found: s.to, state: "current" }));
  const files = items.length * 24 + 1;
  const verify = { run, state: "applied", card: plan.card, verify: { checked: files + plan.themes.length, ok: files + plan.themes.length, mismatches: [] }, items, now_current: true, summary: "Your card is now current: every file is as the update made it." };
  return { plan_hash: plan.plan_hash, card: plan.card, undo_id: run, run, resumed: false, files_written: files, files_removed: items.length > 1 ? 3 : 0, themes_switched_off: plan.themes.length, bytes_written: plan.sentence.bytes, verify, summary: verify.summary };
}

export function mockCareUndone(card: string, run: string, plan: CarePlan | undefined): CareUndoView {
  const items = plan?.steps.filter((s) => s.kind === "startup" || s.kind === "app").length ?? 0;
  return { run, card, state: "undone", files_restored: items * 8, files_removed: items * 16 + 1, themes_switched_on: plan?.themes.length ?? 0, summary: "Your card is back as it was." };
}
